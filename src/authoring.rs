//! Transactional authoring in material coordinates, independent of UI and solver.
//! Compile before accepting an edit. Reset physical state only when Edit requests it.
use crate::{
    garment::{
        CompiledGarment, GarmentTemplate, curves,
        grading::apply as apply_grading,
        markings::{self, CornerTreatment, Notch, NotchKind},
        meshing::MeshingSettings,
        polygon::PolygonPattern,
        seam::{
            BoundaryRef, SeamSpec,
            rewrite::{self, Piece},
        },
        template::{Fabric, FabricProperties, FabricProvenance, MAX_PANELS, Panel, Placement},
    },
    model::{Pattern, State},
};
use glam::{DQuat, DVec2, DVec3, EulerRot};
pub mod arrange2d;
pub mod clipboard;
pub mod constructions;
mod geometry;
mod linked;
mod sewn_edit;
mod topology;
use crate::garment::shapes::{self, BooleanOp, MirrorAxis, Primitive};

/// A contour corner is the start of a named outgoing boundary, never a mesh index.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct ConstructionRef {
    pub panel: String,
    pub edge: String,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub enum PointConstruction {
    Project,
    /// Signed distance from the reference boundary's start along its infinite line.
    Distance(f64),
    /// Signed offset from the projected point, toward +90 degrees in board (u,v).
    Perpendicular(f64),
    /// Intersection with a second straight boundary, resolved in board space.
    Intersection(ConstructionRef),
}

/// Which part of a slashed piece turns to open the wedge, looking along the slash line from its
/// first point to its second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub enum SpreadSide {
    Left,
    #[default]
    Right,
    Both,
}

/// Every edit. Agents send one through the generic `edit` tool as `{"Sew": {fields}}` (see
/// `crate::agent_edit`). Lengths are metres unless a field's name says otherwise.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Command {
    ConstructPoint {
        target: ConstructionRef,
        reference: ConstructionRef,
        operation: PointConstruction,
    },
    /// Add a fitted contour without changing existing boundary identities.
    Freehand {
        samples: Vec<DVec2>,
        tolerance_m: f64,
        meshing: MeshingSettings,
        fabric: String,
    },
    Paste {
        clipboard: clipboard::PatternClipboard,
        center: DVec2,
    },
    LayoutGroup {
        panels: Vec<String>,
        delta: DVec2,
    },
    Primitive {
        kind: Primitive,
        size: DVec2,
        sweep_degrees: f64,
        origin: DVec2,
        meshing: MeshingSettings,
        fabric: String,
        replace: bool,
    },
    Mirror {
        panel: String,
        axis: MirrorAxis,
        copy_side: Option<i8>,
    },
    LinkedMirror {
        panel: String,
        axis: MirrorAxis,
    },
    UnlinkMirror {
        panel: String,
    },
    Boolean {
        a: String,
        b: String,
        op: BooleanOp,
        keep_tool: bool,
    },
    InternalLine {
        panel: String,
        points: Vec<DVec2>,
        tangents: Vec<DVec2>,
    },
    /// Add a closed internal polygon/shape to a drafted panel. One undo step.
    InternalPolygon {
        panel: String,
        points: Vec<DVec2>,
        #[serde(default)]
        tangents: Vec<DVec2>,
    },
    RemoveLine {
        panel: String,
        line: String,
    },
    Ruffle {
        panel: String,
        line: String,
        width: f64,
        ratio: f64,
    },
    Polygon {
        points: Vec<DVec2>,
        tangents: Vec<DVec2>,
        meshing: MeshingSettings,
        fabric: String,
        replace: bool,
    },
    Place {
        panel: String,
        placement: Placement,
    },
    /// Body arrangement: rigid placement plus an optional cylindrical wrap (EXO-AV-002).
    Arrange {
        panel: String,
        placement: Placement,
        wrap: Option<crate::garment::template::PanelWrap>,
    },
    /// One world-space rigid transform about a shared pivot; material UVs stay fixed.
    PlaceGroup {
        panels: Vec<String>,
        pivot: DVec3,
        translation: DVec3,
        rotation: DQuat,
    },
    Shape {
        panel: String,
        polygon: PolygonPattern,
    },
    /// Exact numeric size of a rectangular panel, in metres.
    Dimensions {
        panel: String,
        width: f64,
        height: f64,
    },
    /// Place one contour point at exact material coordinates, in metres.
    Anchor {
        panel: String,
        anchor: usize,
        position: DVec2,
    },
    /// Translate a selection of contour points by a material delta, in metres.
    MovePoints {
        panel: String,
        points: Vec<usize>,
        delta: DVec2,
    },
    /// A style-line change made from the 3D view, on one piece or on both sides of a seam
    /// line, by material amounts: contour points moved; outline edges bent, both Bézier
    /// handles moving by the amount so the edge's middle moves three quarters of it (a straight
    /// edge first gets handles a third of the way from each end); and edges scaled about the
    /// middle of their chord. Seams along changed edges, or along edges whose ends moved, take
    /// up the length difference (easing). One undo step.
    StyleLine {
        moves: Vec<(String, Vec<usize>, DVec2)>,
        bends: Vec<(String, String, DVec2)>,
        scales: Vec<(String, String, f64)>,
    },
    /// Move contour selections on several panels by one board-space delta.
    /// Panel presentation rotations are inverted independently; compilation is atomic.
    MovePointGroups {
        groups: Vec<(String, Vec<usize>)>,
        board_delta: DVec2,
    },
    /// Move contour points by an exact metric step given in millimetres.
    Nudge {
        panel: String,
        points: Vec<usize>,
        delta_mm: DVec2,
    },
    /// Insert one contour point on a named boundary at a material arclength in
    /// metres from its first endpoint. The first half keeps the boundary name;
    /// the second half receives a deterministic derived name. Seams on the boundary
    /// become chains over both halves with the same sewn length; notches keep their
    /// arclength, a target length is shared in proportion and grade rules give the
    /// new point the growth of the boundary there.
    SplitBoundary {
        panel: String,
        edge: String,
        at_m: f64,
    },
    /// Create an actual V-shaped cut-and-sewn dart along a straight boundary.
    /// The triangular material wedge is cut away and the two new equal-length
    /// dart legs become a persistent same-panel solver seam. A seam already on the
    /// boundary is cut at the mouth: one part sews the stretch before it and one the
    /// stretch after it, and the other side's stretch facing the mouth is left
    /// unsewn. This is NOT the uncut folded-tuck model used in some garments.
    /// Restricted to straight boundaries without targets, holes, internal lines or
    /// linked mirrors. Stations are fractions; the apex is in metres.
    /// Adapted from Mikyle Couto's PR #66 (e3994ae8), with complete seam-reference
    /// checks and without its unrelated document, export or solver changes.
    DartCutSew {
        panel: String,
        edge: String,
        left_t: f64,
        right_t: f64,
        apex: DVec2,
    },
    /// Remove one contour point and rejoin its two neighbouring boundaries. On sewn,
    /// notched or targeted boundaries the point must lie on the straight line or the
    /// single cubic the two boundaries continue, so the joined boundary keeps their
    /// length; seams, notches, targets and grade rules then move onto it.
    RemovePoint {
        panel: String,
        point: usize,
    },
    /// Curve (true) or straighten (false) both boundaries incident to a point.
    CurvePoint {
        panel: String,
        anchor: usize,
        curved: bool,
    },
    /// Required length of a named boundary, in metres. `0.0` clears the stored
    /// target without moving geometry; a positive value stores and enforces it.
    TargetLength {
        panel: String,
        edge: String,
        target_m: f64,
    },
    /// Per-boundary seam allowance in metres; `0.0` clears it. Draft data: it
    /// never changes the mesh, masses or the physical state.
    SeamAllowance {
        panel: String,
        edge: String,
        width_m: f64,
    },
    /// Corner treatment on the cutting contour at the start of a named boundary.
    /// `Miter` clears the stored entry. Draft data only: never resets the drape.
    SetCornerTreatment {
        panel: String,
        edge: String,
        treatment: CornerTreatment,
    },
    /// Insert (`index: None`) or replace one notch on a named closed boundary.
    SetNotch {
        panel: String,
        edge: String,
        index: Option<usize>,
        notch: Notch,
    },
    /// Place a matched pair of notches on two closed boundaries in a single undo step.
    SetNotchPair {
        panel_a: String,
        edge_a: String,
        notch_a: Notch,
        panel_b: String,
        edge_b: String,
        notch_b: Notch,
    },
    /// Remove one notch by its index in the boundary's list.
    RemoveNotch {
        panel: String,
        edge: String,
        index: usize,
    },
    Layout {
        panel: String,
        origin: DVec2,
    },
    BoardTransform {
        panel: String,
        origin: DVec2,
        rotation_degrees: f64,
    },
    Duplicate {
        panel: String,
    },
    RemovePanel {
        panel: String,
    },
    RemovePanels {
        panels: Vec<String>,
    },
    /// Take pieces off the board and out of the simulation, keeping them (with the seams
    /// among them) in the document's archive. One undo step.
    ArchivePanels {
        panels: Vec<String>,
    },
    /// Cut a piece in two along a straight internal line carried on to the outline and sew
    /// the halves together along the cut. Seams on the cut boundaries are split and moved.
    CutAndSew {
        panel: String,
        line: String,
    },
    /// A diamond-shaped hole whose upper and lower legs are sewn together: a dart that takes
    /// in `width` at its middle and runs `height` along the material's vertical axis.
    DiamondDart {
        panel: String,
        center: DVec2,
        width: f64,
        height: f64,
    },
    /// Carry one end of an internal line on straight up to the outline or the nearest line.
    ExtendLine {
        panel: String,
        line: String,
        at_start: bool,
    },
    /// Carry one end of an open internal line on straight to an outer boundary and split that
    /// boundary at the meeting point in a single transaction.
    CutAndExtend {
        panel: String,
        line: String,
        at_start: bool,
        edge: String,
        at_m: f64,
    },
    /// Split an open internal line in two at one of its inner points.
    SplitLine {
        panel: String,
        line: String,
        point: usize,
    },
    /// Unfold a half piece across its straight boundary `edge` into the whole piece.
    Unfold {
        panel: String,
        edge: String,
    },
    /// Merge the two pieces a seam joins edge to edge into one; the seam disappears.
    MergeAlongSeam {
        seam: String,
    },
    /// Remove segment `segment` (from point `segment` to the next) of internal line `line`.
    TrimLine {
        panel: String,
        line: String,
        segment: usize,
    },
    /// Make the closed internal shape `line` the outline of `panel`.
    ReplaceOutline {
        panel: String,
        line: String,
    },
    /// Slash `panel` along its straight internal line `line` and turn one part, or both by
    /// half, about where the line leaves the outline beyond its second point, opening a wedge
    /// of `degrees` at its first point.
    SlashSpread {
        panel: String,
        line: String,
        degrees: f64,
        side: SpreadSide,
    },
    /// Bring archived pieces back where they were.
    RestoreArchived {
        id: String,
    },
    /// Drop archived pieces for good.
    DeleteArchived {
        id: String,
    },
    Sew {
        a: BoundaryRef,
        b: BoundaryRef,
        reverse: bool,
        ease: bool,
    },
    /// Several 1:1 seams at once (automatic sewing): one undo step. Each entry is
    /// `(a, b, reverse, ease)` as for `Sew`.
    SewMany {
        seams: Vec<(BoundaryRef, BoundaryRef, bool, bool)>,
    },
    /// Replace an existing seam or create one ordered M:N rest-arclength relation.
    SewChain {
        seam: Option<String>,
        a: Vec<BoundaryRef>,
        b: Vec<BoundaryRef>,
        reverse: bool,
        ease: bool,
    },
    RemoveSeam {
        seam: String,
    },
    /// The torn stretches of `seam`, as shares of its length, replacing the ones it had: tear
    /// it, change its tears, or mend them all (`tears` empty). Overlapping tears are merged.
    /// One undo step.
    SetSeamTears {
        seam: String,
        tears: Vec<[f64; 2]>,
    },
    /// The breaking strength of `seam`, in newtons per metre of seam; `None`, it never breaks.
    /// While simulating, a stitch pulled harder than that for a moment breaks. One undo step.
    SetSeamStrength {
        seam: String,
        strength: Option<f64>,
    },
    /// Stitches that broke while simulating: the stretches they sewed join their seams' tears.
    /// One undo step for all of them.
    BreakStitches {
        breaks: Vec<crate::garment::seam_break::StitchBreak>,
    },
    /// Turn `panel`'s grain to `degrees` (warp direction in its material, counter-clockwise from
    /// its x axis): the fabric's warp and weft, and its texture, follow. One undo step.
    SetPanelGrain {
        panel: String,
        degrees: f64,
    },
    /// Replace `panel`'s cutting data (how many as drawn and mirrored, the fold boundary, the
    /// cutting category and notes). Draft data only: rest geometry, the mesh and the drape stay.
    /// One undo step.
    SetPanelCutting {
        panel: String,
        cutting: crate::garment::template::CutInfo,
    },
    /// Move `panel`'s fabric texture to sit `offset` (material metres) across it; zero puts it
    /// back. Looks only. One undo step.
    SetTextureOffset {
        panel: String,
        offset: DVec2,
    },
    /// Replace the UV layout used by exports and the baked atlas (island placements by piece
    /// id; empty puts every piece back to the automatic layout). Looks only, never the editor's
    /// view. One undo step, named `name`.
    #[serde(skip)]
    SetUvLayout {
        layout: std::collections::BTreeMap<String, crate::garment::uv_layout::UvPlacement>,
        #[serde(skip)]
        name: &'static str,
    },
    /// Mesh `panels` as quads (an even grid of squares along each piece's grain inside) or as
    /// free triangles. One undo step.
    SetMeshQuads {
        panels: Vec<String>,
        quads: bool,
    },
    /// The finer-meshed zones of each listed piece, replacing the ones it had (none: meshed
    /// evenly again). The pieces keep their drape. One undo step.
    SetMeshRefinement {
        zones: std::collections::BTreeMap<String, Vec<crate::garment::meshing::RefineZone>>,
    },
    /// Brush steam onto the cloth: the stamps of one stroke. One undo step.
    AddSteam {
        stamps: Vec<crate::garment::steam::SteamStamp>,
    },
    /// Take steam off: the stamps of a piece whose centres lie within a radius of any point of
    /// an eraser stroke (piece, points, radius), every stamp of `panels`, or every stamp when
    /// `panels` is empty and no eraser is given. One undo step.
    RemoveSteam {
        panels: Vec<String>,
        eraser: Option<(String, Vec<DVec2>, f64)>,
    },
    /// Delete several seams at once. One undo step.
    RemoveSeams {
        seams: Vec<String>,
    },
    /// Switch seams on or off: an inactive seam stays in the document but is not sewn.
    /// One undo step.
    SetSeamsActive {
        seams: Vec<String>,
        active: bool,
    },
    FabricAppearance {
        fabric: String,
        appearance: Option<crate::garment::appearance::FabricAppearance>,
    },
    /// Set appearance for one or more panels, cloning a shared fabric if other panels still use it.
    PanelFabricAppearance {
        panels: Vec<String>,
        appearance: Option<crate::garment::appearance::FabricAppearance>,
    },
    /// Rename a pattern piece (display name only; piece ID and physics stay unchanged).
    RenamePanel {
        panel: String,
        name: String,
    },
    /// Add closed internal rectangles or ellipses to a panel: `count` copies whose centres are
    /// `interval_m` apart along `angle_degrees` (0° up, 90° right), starting at `center`
    /// (material coordinates). One undo step.
    InternalShape {
        panel: String,
        kind: crate::garment::shapes2d::InternalShapeKind,
        center: DVec2,
        size: DVec2,
        count: u32,
        interval_m: f64,
        angle_degrees: f64,
    },
    /// Cut a closed internal shape out of its panel as a hole.
    ConvertToHole {
        panel: String,
        line: String,
    },
    /// Fill a hole back in, leaving a closed internal shape along its rim.
    ConvertToInternalShape {
        panel: String,
        hole: usize,
    },
    /// Create a spiral strip pattern with its bounds' corner at `origin` on the board.
    Spiral {
        spiral: crate::garment::shapes2d::Spiral,
        origin: DVec2,
        meshing: MeshingSettings,
        fabric: String,
    },
    /// Rotate and scale contour points of several panels about a board pivot. Bézier handles
    /// attached to the moved points follow the same transform. One undo step.
    TransformPointGroups {
        groups: Vec<(String, Vec<usize>)>,
        pivot: DVec2,
        rotation_degrees: f64,
        scale: DVec2,
    },
    /// Line contour points of several panels up along one board axis. `reference` is the
    /// point the `ToPoint*` modes align to.
    AlignPointGroups {
        groups: Vec<(String, Vec<usize>)>,
        mode: arrange2d::AlignMode,
        reference: Option<(String, usize)>,
    },
    /// Scale a whole drafted panel (contour, holes, internal lines and pins) about its centre.
    ScalePanel {
        panel: String,
        scale: DVec2,
    },
    /// The garment a Python script saved, in place of the current one. Pieces whose outline
    /// the script changed are laid back to their own corner of the material frame. One undo
    /// step.
    RunScript {
        template: Box<GarmentTemplate>,
    },
    /// Auto fit: scale several pieces at once, each about its centre along its material axes,
    /// as the garment is resized for another body. Seams along scaled pieces take up the
    /// length differences (easing). One undo step.
    FitPieces {
        scales: Vec<(String, DVec2)>,
    },
    /// Line panels up on the board with a reference panel's edges or centre.
    AlignPanels {
        panels: Vec<String>,
        reference: String,
        mode: arrange2d::AlignMode,
    },
    /// Space panels on the board along one axis with a fixed gap between their bounds.
    DistributePanels {
        panels: Vec<String>,
        axis: arrange2d::Axis,
        gap_m: f64,
    },
    /// Change a boundary's length by scaling it about the end that stays: `moving` is the end
    /// that moves (`Center` moves both ends by the same amount). The curve keeps its shape and
    /// the handles of the neighbouring boundaries follow the moved points. A stored target
    /// length on the boundary becomes the new length.
    SetLength {
        panel: String,
        edge: String,
        length_m: f64,
        moving: arrange2d::SegmentEnd,
    },
    /// Turn and move the `moved` boundary's piece on the board so that boundary lies along the
    /// `reference` boundary, running the other way round, as two pieces sewn edge to edge.
    /// Each side is (panel, boundary). Board layout only; the cloth is not touched.
    MatchUp {
        reference: (String, String),
        moved: (String, String),
        anchor: arrange2d::SegmentEnd,
    },
    /// Copy a closed internal shape as a new piece of its panel's fabric. `origin` is where
    /// the shape's material origin lands on the board.
    CloneShapeAsPanel {
        panel: String,
        line: String,
        origin: DVec2,
    },
    /// Copy a piece's outline as a closed internal shape inside `target`, centred on `center`
    /// (material coordinates of `target`).
    ClonePanelAsShape {
        source: String,
        target: String,
        center: DVec2,
    },
    /// Internal lines set off from a boundary or open internal line (`path`): `count` copies
    /// `distance_m` apart into the piece (`reverse`: the other side), cut at the outline and,
    /// with `extend`, prolonged up to it. Without `path`, closed internal shapes inset from
    /// the whole outline.
    OffsetAsLines {
        panel: String,
        path: Option<String>,
        count: u32,
        distance_m: f64,
        reverse: bool,
        extend: bool,
    },
    /// A straight internal line leaving `path` at arclength `at_m` from its start, turned
    /// `angle_degrees` towards the material (90° is perpendicular), `length_m` long or up to
    /// the outline when `None`.
    PerpendicularLine {
        panel: String,
        path: String,
        at_m: f64,
        angle_degrees: f64,
        length_m: Option<f64>,
        reverse: bool,
    },
    /// Lay pleats across `panel` along its segment `edge`: `count` pleats of `kind`, each
    /// hiding twice `depth_m` of fabric, as folded straight internal lines (one group) running
    /// into the piece, with tacks closing each pleat at the segment when `tack`. One undo step.
    AddPleats {
        panel: String,
        edge: String,
        count: usize,
        depth_m: f64,
        kind: crate::garment::pleats::PleatKind,
        tack: bool,
    },
    /// Close the pleats of internal-line group `group` of `panel` with tacks where they leave
    /// their segment, as Pleats does with its tack option: the lines are read in order across
    /// the piece with their fold angles, an outer and an inner crease per knife pleat, outer,
    /// inner, inner, outer per box pleat. Pleats tacked already are left alone. One undo step.
    TackPleats {
        panel: String,
        group: String,
    },
    /// Remove contour points that start a boundary shorter than `overlap_m`, and internal line
    /// anchors closer than that, on the given panels; with `straight_degrees`, also contour
    /// points between two straight boundaries turning less than that. Boundaries used by
    /// seams, targets, allowances or notches keep their points.
    CleanUpPoints {
        panels: Vec<String>,
        overlap_m: f64,
        straight_degrees: Option<f64>,
    },
    /// Put internal lines of one panel in one group, joining any groups they already belong
    /// to. Grouped lines are selected and moved together on the board.
    GroupLines {
        panel: String,
        lines: Vec<String>,
    },
    /// Dissolve the group of internal line `line`.
    UngroupLines {
        panel: String,
        line: String,
    },
    /// Reduce the curve points of drafted outlines and internal lines, keeping `ratio` (0–1) of
    /// the smooth points that carry curves. Corners, and points on boundaries used by seams,
    /// targets, allowances or notches, stay. Merged spans are refitted to the old curve.
    OptimizeCurvePoints {
        panels: Vec<String>,
        ratio: f64,
    },
    /// Replace the 2D board locks: which panels cannot be picked there and whether internal
    /// lines are locked. A selection aid with no physical effect; one undo step.
    SetBoardLocks {
        panels: std::collections::BTreeSet<String>,
        internal_lines: bool,
    },
    /// Hold the authored pins on to the avatar while an animation records, or let them go.
    AttachPins {
        attached: bool,
    },
    /// Flip the front face of pieces (a look only). One undo step.
    FlipNormals {
        panels: Vec<String>,
    },
    /// Set the angle at which a seam's pieces meet, or clear it (`fold: None`). One undo step.
    SetSeamFold {
        seam: String,
        fold: Option<crate::garment::template::SeamFold>,
    },
    /// Put a zipper on a seam, move its slider, or take it off (`zipper: None`). One undo step.
    SetSeamZipper {
        seam: String,
        zipper: Option<crate::garment::template::SeamZipper>,
    },
    /// Hold two points of the cloth together. One undo step.
    AddTack {
        tack: crate::garment::template::Tack,
    },
    /// Remove tacks by id. One undo step.
    RemoveTacks {
        ids: Vec<String>,
    },
    /// Fold an internal line (angle and strength), replacing the fold there, or unfold it
    /// (`fold: None`). One undo step.
    SetLineFold {
        panel: String,
        line: String,
        fold: Option<crate::garment::template::LineFold>,
    },
    /// Put an elastic or tape on a contour segment or internal line, replacing the one there,
    /// or remove it (`spring: None`). One undo step.
    SetLineSpring {
        panel: String,
        line: String,
        spring: Option<crate::garment::template::LineSpring>,
    },
    /// Set the shrinkage of pieces, percent [warp, weft] (100, 100 clears it). One undo step.
    SetShrink {
        panels: Vec<String>,
        warp: f64,
        weft: f64,
    },
    /// Set the inflating pressure of pieces, Pa (0 clears it). One undo step.
    SetPressure {
        panels: Vec<String>,
        pressure: f64,
    },
    /// Strengthen pieces (their fabric simulated `STRENGTHEN_FACTOR` times stiffer) or return
    /// them to normal. One undo step.
    Strengthen {
        panels: Vec<String>,
        on: bool,
    },
    /// Put pieces on a simulation layer (0 clears it): where pieces of different layers touch,
    /// only the outer one gives way. One undo step.
    SetLayer {
        panels: Vec<String>,
        layer: u32,
    },
    /// Create or replace a nonphysical placement, addressed by its stable ID.
    SetGraphic {
        placement: crate::garment::graphics::GraphicPlacement,
    },
    RemoveGraphic {
        id: String,
    },
    SetTrim {
        trim: crate::garment::trims::Trim,
    },
    RemoveTrim {
        id: String,
    },
    /// Repeat a nonphysical trim using a panel-local offset in metres.
    RepeatTrim {
        id: String,
        copies: usize,
        offset_m: DVec2,
    },
    Fabric {
        panel: String,
        name: String,
        properties: FabricProperties,
        all_panels: bool,
        // Where `properties` came from, when the app knows: a library preset or a measured fit.
        // `None` keeps the fabric's own provenance (`edited` is derived on save); a fabric of
        // unknown source becomes `custom` only when its values change. Set by the app, never
        // read from a command's JSON. A plain comment, not a doc comment: `agent_edit` parses
        // this enum's source and does not read doc comments on the fields of a variant.
        #[serde(skip)]
        provenance: Option<FabricProvenance>,
    },
    /// Add a copy of a fabric (its physics and its look) under a new id, cut from no piece
    /// yet.
    DuplicateFabric {
        fabric: String,
    },
    /// Cut `panels` from an existing fabric.
    AssignFabric {
        panels: Vec<String>,
        fabric: String,
    },
}

/// Semantic snapshot of the current selection used to resolve a Delete action.
/// References only stable panel, boundary, and seam IDs, never mesh indices.
#[derive(Clone, Debug, Default)]
pub struct DeleteSelection {
    pub seam: Option<String>,
    pub edge: Option<BoundaryRef>,
    pub point: Option<(String, usize)>,
    pub panels: Vec<String>,
}

fn same_boundary_ref(a: &BoundaryRef, b: &BoundaryRef) -> bool {
    a.panel == b.panel && a.edge == b.edge && (a.edge.is_some() || a.side == b.side)
}

/// Resolve the transactional [`Command`] executed by a Delete action for `selection`.
///
/// Precedence follows specificity of the semantic selection:
/// 1. Selected boundary (`edge`): if `selection.seam` names a seam on this boundary, remove
///    that seam; otherwise if referenced by exactly one seam, remove that seam; otherwise if
///    unsewn and naming an internal line or internal shape on its panel, remove that internal
///    line/shape; otherwise return `None` (never delete an unrelated seam or panel when a
///    boundary is selected).
/// 2. Explicit selected seam (`seam`) when no boundary is selected (if still present in
///    `template.seams`).
/// 3. Selected contour point (`point`), if it still exists on its polygon.
/// 4. Selected panels (`panels`), filtered to existing panel IDs.
pub fn delete_command(template: &GarmentTemplate, selection: &DeleteSelection) -> Option<Command> {
    if let Some(edge) = &selection.edge {
        let edge_seams: Vec<String> = template
            .seams
            .iter()
            .filter(|s| s.references().any(|r| same_boundary_ref(edge, r)))
            .map(|s| s.id.clone())
            .collect();
        if let Some(id) = &selection.seam
            && edge_seams.contains(id)
        {
            return Some(Command::RemoveSeam { seam: id.clone() });
        }
        if edge_seams.len() == 1 {
            return Some(Command::RemoveSeam {
                seam: edge_seams[0].clone(),
            });
        }
        if edge_seams.is_empty()
            && let Some(line) = &edge.edge
            && template
                .panels
                .iter()
                .find(|p| p.id == edge.panel)
                .and_then(|p| p.polygon.as_ref())
                .is_some_and(|poly| poly.lines.iter().any(|l| l.id == *line))
        {
            return Some(Command::RemoveLine {
                panel: edge.panel.clone(),
                line: line.clone(),
            });
        }
        return None;
    }
    if let Some(id) = &selection.seam
        && template.seams.iter().any(|s| s.id == *id)
    {
        return Some(Command::RemoveSeam { seam: id.clone() });
    }
    if let Some((panel, point)) = &selection.point
        && template
            .panels
            .iter()
            .find(|p| p.id == *panel)
            .and_then(|p| p.polygon.as_ref())
            .is_some_and(|poly| *point < poly.points.len())
    {
        return Some(Command::RemovePoint {
            panel: panel.clone(),
            point: *point,
        });
    }
    let mut panels = Vec::new();
    for id in &selection.panels {
        if template.panels.iter().any(|p| p.id == *id) && !panels.contains(id) {
            panels.push(id.clone());
        }
    }
    if !panels.is_empty() {
        return Some(Command::RemovePanels { panels });
    }
    None
}

impl Command {
    /// The edit's name, as the history lists it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::ConstructPoint { .. } => "Construct point",
            Self::Freehand { .. } => "Freehand piece",
            Self::Paste { .. } => "Paste",
            Self::LayoutGroup { .. } => "Lay out pieces",
            Self::Primitive { .. } => "Add shape",
            Self::Mirror { .. } => "Mirror",
            Self::LinkedMirror { .. } => "Linked mirror",
            Self::UnlinkMirror { .. } => "Unlink mirror",
            Self::Boolean { .. } => "Boolean",
            Self::InternalLine { .. } => "Internal line",
            Self::InternalPolygon { .. } => "Internal shape",
            Self::RemoveLine { .. } => "Remove line",
            Self::Ruffle { .. } => "Ruffle",
            Self::Polygon { .. } => "Draw piece",
            Self::Place { .. } => "Place piece",
            Self::Arrange { .. } => "Arrange pieces",
            Self::PlaceGroup { .. } => "Move pieces in 3D",
            Self::Shape { .. } => "Edit outline",
            Self::Dimensions { .. } => "Resize piece",
            Self::Anchor { .. } => "Anchor piece",
            Self::MovePoints { .. } => "Move points",
            Self::StyleLine { .. } => "Style line",
            Self::FitPieces { .. } => "Auto fit",
            Self::RunScript { .. } => "Python script",
            Self::MovePointGroups { .. } => "Move point groups",
            Self::Nudge { .. } => "Nudge",
            Self::SplitBoundary { .. } => "Add point",
            Self::DartCutSew { .. } => "Dart",
            Self::RemovePoint { .. } => "Delete point",
            Self::CurvePoint { .. } => "Curve point",
            Self::TargetLength { .. } => "Target length",
            Self::SeamAllowance { .. } => "Seam allowance",
            Self::SetCornerTreatment { .. } => "Corner treatment",
            Self::SetNotch { .. } => "Notch",
            Self::SetNotchPair { .. } => "Matched notches",
            Self::RemoveNotch { .. } => "Remove notch",
            Self::Layout { .. } => "Move piece in 2D",
            Self::BoardTransform { .. } => "Transform on the board",
            Self::Duplicate { .. } => "Duplicate",
            Self::RemovePanel { .. } => "Delete piece",
            Self::RemovePanels { .. } => "Delete pieces",
            Self::ArchivePanels { .. } => "Archive pieces",
            Self::CutAndSew { .. } => "Cut and sew",
            Self::DiamondDart { .. } => "Diamond dart",
            Self::ExtendLine { .. } => "Extend line",
            Self::CutAndExtend { .. } => "Cut and extend",
            Self::SplitLine { .. } => "Split along line",
            Self::Unfold { .. } => "Unfold",
            Self::MergeAlongSeam { .. } => "Merge along seam",
            Self::ReplaceOutline { .. } => "Replace outline",
            Self::TrimLine { .. } => "Trim line",
            Self::SlashSpread { .. } => "Slash and spread",
            Self::RestoreArchived { .. } => "Restore archived",
            Self::DeleteArchived { .. } => "Delete archived",
            Self::Sew { .. } => "Sew",
            Self::SewMany { .. } => "Auto sewing",
            Self::SewChain { .. } => "Sew segments",
            Self::RemoveSeam { .. } => "Remove seam",
            Self::RemoveSeams { .. } => "Remove seams",
            Self::AddSteam { .. } => "Steam",
            Self::SetSeamTears { .. } => "Tear seam",
            Self::SetSeamStrength { .. } => "Seam strength",
            Self::BreakStitches { .. } => "Seam broke",
            Self::SetTextureOffset { .. } => "Edit texture",
            Self::SetUvLayout { name, .. } => name,
            Self::SetPanelGrain { .. } => "Grain",
            Self::SetPanelCutting { .. } => "Cutting data",
            Self::SetMeshQuads { quads: true, .. } => "Convert to quads",
            Self::SetMeshQuads { quads: false, .. } => "Convert to triangles",
            Self::SetMeshRefinement { .. } => "Subdivide mesh",
            Self::RemoveSteam { .. } => "Remove steam",
            Self::SetSeamsActive { active: true, .. } => "Activate seams",
            Self::SetSeamsActive { active: false, .. } => "Deactivate seams",
            Self::FabricAppearance { .. } => "Fabric appearance",
            Self::PanelFabricAppearance { .. } => "Fabric appearance",
            Self::RenamePanel { .. } => "Rename piece",
            Self::InternalShape { .. } => "Internal shape",
            Self::ConvertToHole { .. } => "Cut hole",
            Self::ConvertToInternalShape { .. } => "Fill hole",
            Self::Spiral { .. } => "Spiral",
            Self::TransformPointGroups { .. } => "Transform points",
            Self::AlignPointGroups { .. } => "Align points",
            Self::ScalePanel { .. } => "Scale piece",
            Self::AlignPanels { .. } => "Align pieces",
            Self::DistributePanels { .. } => "Distribute pieces",
            Self::SetLength { .. } => "Set length",
            Self::MatchUp { .. } => "Match up",
            Self::CloneShapeAsPanel { .. } => "Clone shape as piece",
            Self::ClonePanelAsShape { .. } => "Clone outline as shape",
            Self::OffsetAsLines { .. } => "Offset as lines",
            Self::PerpendicularLine { .. } => "Perpendicular line",
            Self::AddPleats { .. } => "Pleats",
            Self::TackPleats { .. } => "Pleat sewing",
            Self::CleanUpPoints { .. } => "Clean up points",
            Self::GroupLines { .. } => "Group lines",
            Self::UngroupLines { .. } => "Ungroup lines",
            Self::OptimizeCurvePoints { .. } => "Optimize curve points",
            Self::SetBoardLocks { .. } => "Lock on the board",
            Self::AttachPins { attached: true } => "Attach pins to the avatar",
            Self::AttachPins { attached: false } => "Detach pins from the avatar",
            Self::FlipNormals { .. } => "Flip faces",
            Self::SetSeamFold { .. } => "Seam fold",
            Self::SetSeamZipper { .. } => "Zipper",
            Self::AddTack { .. } => "Tack",
            Self::RemoveTacks { .. } => "Remove tacks",
            Self::SetLineFold { .. } => "Line fold",
            Self::SetLineSpring { .. } => "Line elastic",
            Self::SetShrink { .. } => "Shrink",
            Self::SetPressure { .. } => "Pressure",
            Self::Strengthen { .. } => "Strengthen",
            Self::SetLayer { .. } => "Layer",
            Self::SetGraphic { .. } => "Graphic",
            Self::RemoveGraphic { .. } => "Remove graphic",
            Self::SetTrim { .. } => "Trim",
            Self::RemoveTrim { .. } => "Remove trim",
            Self::RepeatTrim { .. } => "Repeat trim",
            Self::Fabric { .. } => "Fabric",
            Self::DuplicateFabric { .. } => "Copy fabric",
            Self::AssignFabric { .. } => "Assign fabric",
        }
    }
}

pub struct Edit {
    pub template: GarmentTemplate,
    pub garment: CompiledGarment,
    pub selected: Option<String>,
    pub reset_simulation: bool,
    /// Contour point index created by this edit, when the command inserted one.
    pub new_point: Option<usize>,
    /// Number of stored seams of archived pieces removed by this edit.
    pub dropped_archived_seams: usize,
}

#[derive(Clone, Copy)]
enum ArchivedSeamCountMode {
    Zero,
    Restore,
    DropDiff,
}

fn archived_seam_count_mode(command: &Command) -> ArchivedSeamCountMode {
    match command {
        Command::ArchivePanels { .. } | Command::DeleteArchived { .. } => {
            ArchivedSeamCountMode::Zero
        }
        Command::RestoreArchived { .. } => ArchivedSeamCountMode::Restore,
        _ => ArchivedSeamCountMode::DropDiff,
    }
}

fn stored_archived_seam_count(t: &GarmentTemplate) -> usize {
    t.archive
        .iter()
        .map(|entry| entry.seams.len() + entry.pieces.seam_count())
        .sum()
}

fn count_dropped_archived_seams_with_mode(
    before: &GarmentTemplate,
    after: &GarmentTemplate,
    mode: ArchivedSeamCountMode,
) -> usize {
    match mode {
        ArchivedSeamCountMode::Zero => 0,
        ArchivedSeamCountMode::Restore => {
            let removed_from_archive = stored_archived_seam_count(before)
                .saturating_sub(stored_archived_seam_count(after));
            let restored_to_live = after.seams.len().saturating_sub(before.seams.len());
            removed_from_archive.saturating_sub(restored_to_live)
        }
        ArchivedSeamCountMode::DropDiff => {
            stored_archived_seam_count(before).saturating_sub(stored_archived_seam_count(after))
        }
    }
}

/// Count how many stored seams of archived pieces were removed when `command`
/// transformed `before` into `after`.
pub fn count_dropped_archived_seams(
    before: &GarmentTemplate,
    after: &GarmentTemplate,
    command: &Command,
) -> usize {
    count_dropped_archived_seams_with_mode(before, after, archived_seam_count_mode(command))
}

impl Edit {
    /// Like [`Edit::state_keeping_drape`], and a draped panel that only moved in 3D (the same
    /// mesh, its placement turned and shifted, its arrangement following that motion exactly)
    /// is carried along with its drape instead of being laid out again: every point takes the
    /// same rigid motion and starts at rest. Panels holding authored pins are laid out as
    /// before, since their pins stay where they are. `before` is the template the edit was
    /// made from.
    pub fn state_moving_drape(
        &self,
        before: &GarmentTemplate,
        previous: &CompiledGarment,
        state: &State,
    ) -> State {
        let mut next = self.state_keeping_drape(previous, state);
        if state.x.len() != previous.mesh.uv.len() || state.v.len() != state.x.len() {
            return next;
        }
        for new in &self.garment.panels {
            let Some(old) = previous.panels.iter().find(|p| p.id == new.id) else {
                continue;
            };
            let (a, b) = (old.vertices.clone(), new.vertices.clone());
            let placement = |t: &GarmentTemplate| {
                t.panels
                    .iter()
                    .find(|p| p.id == new.id)
                    .map(|p| p.placement.clone())
            };
            let (Some(from), Some(to)) = (placement(before), placement(&self.template)) else {
                continue;
            };
            if a.len() != b.len()
                || previous.mesh.uv[a.clone()] != self.garment.mesh.uv[b.clone()]
                || (from.translation == to.translation
                    && from.rotation_degrees == to.rotation_degrees)
                || self.garment.authored_holds[b.clone()].iter().any(|h| *h)
                || previous.authored_holds[a.clone()].iter().any(|h| *h)
            {
                continue;
            }
            let (q, t) = from.motion_to(&to);
            let follows = previous.arrangement_positions[a.clone()]
                .iter()
                .zip(&self.garment.arrangement_positions[b.clone()])
                .all(|(old, new)| (q * *old + t).distance(*new) < 1e-7);
            let draped = state.x[a.clone()]
                .iter()
                .zip(&previous.arrangement_positions[a.clone()])
                .any(|(x, rest)| x.distance(*rest) > 1e-9);
            if !follows || !draped {
                continue;
            }
            for (old_i, new_i) in a.zip(b) {
                next.x[new_i] = q * state.x[old_i] + t;
                next.v[new_i] = DVec3::ZERO;
            }
        }
        next
    }
    /// When `old` and `new` share the same 3D orientation and wrap (differing at most by a
    /// planar `normalize` origin shift), returns the 2D UV offset taking `old`'s material
    /// coordinates into `new`'s material coordinate frame (`old_uv + shift` aligns with
    /// `new_uv`). Transferring draped positions over planar 2D UV avoids cylindrical chord
    /// distortion when a wrapped panel (`PanelWrap`) is remeshed.
    fn planar_uv_shift(
        &self,
        previous: &CompiledGarment,
        panel_id: &str,
        old_vertices: &std::ops::Range<usize>,
    ) -> Option<DVec2> {
        if old_vertices.is_empty() {
            return None;
        }
        let panel = self.template.panels.iter().find(|p| p.id == panel_id)?;
        let wrap = self.template.panel_wraps.get(panel_id);
        let expected = |i: usize| {
            let uv = previous.mesh.uv[i];
            let local = DVec3::new(uv.x, -uv.y, 0.0);
            let local = wrap.map_or(local, |w| w.bend(local));
            panel.placement.transform(local)
        };
        let first_delta =
            previous.arrangement_positions[old_vertices.start] - expected(old_vertices.start);
        if !first_delta.is_finite() {
            return None;
        }
        let consistent = old_vertices.clone().skip(1).all(|i| {
            let delta = previous.arrangement_positions[i] - expected(i);
            delta.distance(first_delta) < 1e-6
        });
        if !consistent {
            return None;
        }
        let local_delta = panel.placement.rotation().inverse() * first_delta;
        if local_delta.z.abs() > 1e-6 {
            return None;
        }
        Some(DVec2::new(local_delta.x, -local_delta.y))
    }
    /// Keep the drape of panels whose compiled rest geometry and arrangement
    /// are unchanged. Match by panel ID and local indices, never global offsets.
    /// New/remeshed/moved panels start from their new arrangement. Solver/contact
    /// caches must still be rebuilt, even when all positions are preserved.
    /// Like [`Edit::state_after`], but a panel whose mesh changed (a 2D edit, a remesh) keeps
    /// its draped shape instead of going back to the flat arrangement: each new vertex takes
    /// the drape of the same spot on the old mesh, with zero velocity. Panels that were still
    /// flat, and panels that only moved, behave as in `state_after`.
    pub fn state_keeping_drape(&self, previous: &CompiledGarment, state: &State) -> State {
        let mut next = self.state_after(previous, state);
        if state.x.len() != previous.mesh.uv.len() || state.v.len() != state.x.len() {
            return next;
        }
        for new in &self.garment.panels {
            let Some(old) = previous.panels.iter().find(|p| p.id == new.id) else {
                continue;
            };
            let (a, b) = (old.vertices.clone(), new.vertices.clone());
            let local =
                |garment: &CompiledGarment, range: &std::ops::Range<usize>, start: usize| {
                    garment.mesh.triangles[range.clone()]
                        .iter()
                        .map(|t| t.vertices.map(|i| i - start))
                        .collect::<Vec<_>>()
                };
            let old_triangles = local(previous, &old.triangles, a.start);
            if previous.mesh.uv[a.clone()] == self.garment.mesh.uv[b.clone()]
                && old_triangles == local(&self.garment, &new.triangles, b.start)
            {
                // Same mesh: copied, or deliberately re-placed (Place, Arrange).
                continue;
            }
            let draped = state.x[a.clone()]
                .iter()
                .zip(&previous.arrangement_positions[a.clone()])
                .any(|(x, rest)| x.distance(*rest) > 1e-9);
            if !draped {
                continue;
            }
            let moved = if let Some(uv_shift) = self.planar_uv_shift(previous, &new.id, &a) {
                let old_planar: Vec<DVec3> = previous.mesh.uv[a.clone()]
                    .iter()
                    .map(|p| {
                        let shifted = *p + uv_shift;
                        DVec3::new(shifted.x, shifted.y, 0.0)
                    })
                    .collect();
                let new_planar: Vec<DVec3> = self.garment.mesh.uv[b.clone()]
                    .iter()
                    .map(|p| DVec3::new(p.x, p.y, 0.0))
                    .collect();
                crate::garment::transfer::transfer_positions(
                    &old_planar,
                    &old_triangles,
                    &state.x[a],
                    &new_planar,
                )
            } else {
                crate::garment::transfer::transfer_positions(
                    &previous.arrangement_positions[a.clone()],
                    &old_triangles,
                    &state.x[a],
                    &self.garment.arrangement_positions[b.clone()],
                )
            };
            next.x[b.clone()].copy_from_slice(&moved);
            for i in b {
                next.v[i] = DVec3::ZERO;
                if let Some(target) = self.garment.mesh.pins[i] {
                    next.x[i] = target;
                }
            }
        }
        next
    }
    pub fn state_after(&self, previous: &CompiledGarment, state: &State) -> State {
        let mut next = self.garment.initial_state.clone();
        next.time = state.time;
        if state.x.len() != previous.mesh.uv.len() || state.v.len() != state.x.len() {
            return next;
        }
        for new in &self.garment.panels {
            let Some(old) = previous.panels.iter().find(|p| p.id == new.id) else {
                continue;
            };
            let a = old.vertices.clone();
            let b = new.vertices.clone();
            if previous.mesh.uv[a.clone()] != self.garment.mesh.uv[b.clone()]
                || previous.arrangement_positions[a.clone()]
                    != self.garment.arrangement_positions[b.clone()]
                || previous.legacy_pins[a.clone()] != self.garment.legacy_pins[b.clone()]
                || !previous.mesh.triangles[old.triangles.clone()]
                    .iter()
                    .map(|t| t.vertices.map(|i| i - a.start))
                    .eq(self.garment.mesh.triangles[new.triangles.clone()]
                        .iter()
                        .map(|t| t.vertices.map(|i| i - b.start)))
            {
                continue;
            }
            next.x[b.clone()].copy_from_slice(&state.x[a.clone()]);
            next.v[b.clone()].copy_from_slice(&state.v[a.clone()]);
            for (old_i, new_i) in a.zip(b) {
                if self.garment.authored_holds[new_i] {
                    let target = self.garment.mesh.pins[new_i].expect("compiled authored target");
                    next.x[new_i] = target;
                    next.v[new_i] = DVec3::ZERO;
                } else if previous.authored_holds[old_i] {
                    // A released hold never resurrects momentum from before pinning.
                    next.v[new_i] = DVec3::ZERO;
                }
            }
        }
        next
    }
}

/// Prepare a pin/release transaction and continuous candidate state. The caller
/// must run its physical initialization gate before recording or installing it.
pub fn prepare_pin_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    panel: &str,
    selection: &[DVec2],
    hold: bool,
) -> Result<(Edit, State), String> {
    prepare_pin_group_edit(
        source,
        compiled,
        state,
        &std::collections::BTreeMap::from([(panel.to_owned(), selection.to_vec())]),
        hold,
    )
}

/// Finer zones for the cloth at `vertices` of `garment` (built from `template`), for
/// [`Command::SetMeshRefinement`]: on each piece with selected points, a new zone covering the
/// triangles whose three corners are selected (those touching a selected point when none
/// is), asking for edges a little over half as long as theirs are now, added to the zones
/// the piece has. Each subdivision halves the triangles there again.
pub fn subdivide_zones(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    vertices: &[usize],
) -> Result<std::collections::BTreeMap<String, Vec<crate::garment::meshing::RefineZone>>, String> {
    use crate::garment::meshing::{MIN_ZONE_EDGE_M, RefineZone};
    /// New longest edge, as a share of the selected triangles' longest edges now.
    const SHARE: f64 = 0.55;
    let selected: std::collections::BTreeSet<usize> = vertices.iter().copied().collect();
    let mut out = std::collections::BTreeMap::new();
    let mut flat = false;
    for range in &garment.panels {
        if !selected.iter().any(|v| range.vertices.contains(v)) {
            continue;
        }
        let Some(polygon) = template
            .panels
            .iter()
            .find(|p| p.id == range.id)
            .and_then(|p| p.polygon.as_ref())
        else {
            flat = true;
            continue;
        };
        let triangles = &garment.mesh.triangles[range.triangles.clone()];
        let mut chosen: Vec<_> = triangles
            .iter()
            .filter(|t| t.vertices.iter().all(|v| selected.contains(v)))
            .collect();
        if chosen.is_empty() {
            chosen = triangles
                .iter()
                .filter(|t| t.vertices.iter().any(|v| selected.contains(v)))
                .collect();
        }
        if chosen.is_empty() {
            continue;
        }
        let corners: Vec<[DVec2; 3]> = chosen
            .iter()
            .map(|t| t.vertices.map(|v| garment.mesh.uv[v]))
            .collect();
        let mut longest: Vec<f64> = corners
            .iter()
            .map(|t| {
                (0..3)
                    .map(|k| t[k].distance(t[(k + 1) % 3]))
                    .fold(0., f64::max)
            })
            .collect();
        longest.sort_by(f64::total_cmp);
        let edge_m = longest[longest.len() / 2] * SHARE;
        if edge_m < MIN_ZONE_EDGE_M {
            return Err(format!(
                "The mesh there is as fine as it goes ({:.1} mm)",
                longest[longest.len() / 2] * 1000.
            ));
        }
        let mut zones = polygon.meshing_settings().refine;
        zones.push(RefineZone {
            triangles: corners,
            edge_m,
        });
        out.insert(range.id.clone(), zones);
    }
    if out.is_empty() {
        return Err(if flat {
            "Only drafted pieces can be subdivided".into()
        } else {
            "Select the cloth to subdivide first".into()
        });
    }
    Ok(out)
}

/// The pieces with points among `vertices` that have finer zones, each with none: what
/// [`Command::SetMeshRefinement`] takes to mesh them evenly again.
pub fn unsubdivide_zones(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    vertices: &[usize],
) -> std::collections::BTreeMap<String, Vec<crate::garment::meshing::RefineZone>> {
    garment
        .panels
        .iter()
        .filter(|range| vertices.iter().any(|v| range.vertices.contains(v)))
        .filter(|range| {
            template
                .panels
                .iter()
                .find(|p| p.id == range.id)
                .and_then(|p| p.polygon.as_ref())
                .is_some_and(|polygon| !polygon.meshing_settings().refine.is_empty())
        })
        .map(|range| (range.id.clone(), vec![]))
        .collect()
}

/// One atomic pin edit across panels. Source freshness and the final candidate
/// are each compiled once, independently of the number of selected panels.
pub fn prepare_pin_group_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    selections: &std::collections::BTreeMap<String, Vec<DVec2>>,
    hold: bool,
) -> Result<(Edit, State), String> {
    use crate::garment::pins::MaterialPinTarget;
    let count = selections
        .values()
        .try_fold(0usize, |n, points| n.checked_add(points.len()));
    if selections.is_empty()
        || selections.len() > MAX_PANELS
        || selections.values().any(Vec::is_empty)
        || !count.is_some_and(|n| (1..=65_536).contains(&n))
    {
        return Err(format!(
            "Select 1..65536 material points on 1..{MAX_PANELS} panels"
        ));
    }
    if source
        .frozen_panels
        .iter()
        .any(|p| selections.contains_key(&p.panel))
    {
        return Err("Release the frozen panel before editing individual pins".into());
    }
    if source
        .deactivated_panels
        .iter()
        .any(|p| selections.contains_key(&p.panel))
    {
        return Err("Activate the piece before editing its pins".into());
    }
    validate_pin_source(source, compiled, state)?;
    if compiled
        .mesh
        .pins
        .iter()
        .zip(&state.x)
        .any(|(pin, x)| pin.is_some_and(|target| target.distance(*x) > 1e-10))
    {
        return Err("Current state disagrees with existing pin targets".into());
    }
    let mut captured = Vec::with_capacity(count.unwrap());
    let mut keys = std::collections::BTreeMap::new();
    for (panel, points) in selections {
        let targets = capture_panel_targets(compiled, state, panel, Some(points))?;
        keys.insert(
            panel.as_str(),
            targets
                .iter()
                .map(|(uv, _)| pin_uv_key(*uv))
                .collect::<std::collections::BTreeSet<_>>(),
        );
        captured.extend(targets.into_iter().map(|(uv, world)| MaterialPinTarget {
            panel: panel.clone(),
            uv,
            world,
        }));
    }
    let mut template = source.clone();
    template.pin_targets.retain(|target| {
        keys.get(target.panel.as_str())
            .is_none_or(|selected| !selected.contains(&pin_uv_key(target.uv)))
    });
    if hold {
        template.pin_targets.extend(captured);
        template.version = 2;
    }
    let garment = template.compile()?;
    let edit = Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: selections.keys().next().cloned(),
        new_point: None,
        dropped_archived_seams: 0,
    };
    let next = edit.state_after(compiled, state);
    Ok((edit, next))
}

/// Move authored pins: the targets of `selections` (per panel, exact material points that are
/// pinned already) shift by `translation`. The pinned points go with them at once; the rest
/// of the cloth keeps its drape and follows them when simulated. One transaction, validated
/// like [`prepare_pin_group_edit`]; the caller checks the resulting state before installing.
pub fn prepare_pin_move_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    selections: &std::collections::BTreeMap<String, Vec<DVec2>>,
    translation: DVec3,
) -> Result<(Edit, State), String> {
    if !translation.is_finite() || translation.length() > 10. {
        return Err("Move pins by a finite distance of at most 10 m".into());
    }
    let count = selections
        .values()
        .try_fold(0usize, |n, points| n.checked_add(points.len()));
    if selections.is_empty()
        || selections.values().any(Vec::is_empty)
        || !count.is_some_and(|n| (1..=65_536).contains(&n))
    {
        return Err("Select 1..65536 pinned points to move".into());
    }
    validate_pin_source(source, compiled, state)?;
    let mut keys = std::collections::BTreeMap::new();
    for (panel, points) in selections {
        let set: std::collections::BTreeSet<_> = points.iter().map(|uv| pin_uv_key(*uv)).collect();
        if set.len() != points.len() {
            return Err("Pin selection contains duplicate coordinates".into());
        }
        keys.insert(panel.as_str(), set);
    }
    let mut template = source.clone();
    let mut moved = 0;
    for target in &mut template.pin_targets {
        if keys
            .get(target.panel.as_str())
            .is_some_and(|set| set.contains(&pin_uv_key(target.uv)))
        {
            target.world += translation;
            moved += 1;
        }
    }
    if moved != count.unwrap_or(0) {
        return Err("Only pinned points can be moved".into());
    }
    let garment = template.compile()?;
    let edit = Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: selections.keys().next().cloned(),
        new_point: None,
        dropped_archived_seams: 0,
    };
    let next = edit.state_after(compiled, state);
    Ok((edit, next))
}

/// Freeze/release a complete sampled panel without consuming history or
/// installing it. Existing individual/legacy pins survive panel release.
pub fn prepare_freeze_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    panel: &str,
    freeze: bool,
) -> Result<(Edit, State), String> {
    use crate::garment::pins::{FrozenPanel, MaterialPinTarget, topology_fingerprint};
    let captured = capture_pin_targets(source, compiled, state, panel, None)?;
    if compiled
        .mesh
        .pins
        .iter()
        .zip(&state.x)
        .any(|(pin, x)| pin.is_some_and(|target| target.distance(*x) > 1e-10))
    {
        return Err("Current state disagrees with existing pin targets".into());
    }
    let mut template = source.clone();
    template.frozen_panels.retain(|p| p.panel != panel);
    if freeze {
        template.frozen_panels.push(FrozenPanel {
            panel: panel.to_owned(),
            topology: topology_fingerprint(compiled, panel)?,
            targets: captured
                .into_iter()
                .map(|(uv, world)| MaterialPinTarget {
                    panel: panel.to_owned(),
                    uv,
                    world,
                })
                .collect(),
        });
        template.version = 2;
    }
    let garment = template.compile()?;
    let edit = Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: Some(panel.to_owned()),
        new_point: None,
        dropped_archived_seams: 0,
    };
    let next = edit.state_after(compiled, state);
    Ok((edit, next))
}

/// Freeze or release a group atomically. Existing freezes are left untouched
/// when freezing, so their captured world targets are never silently replaced.
/// The caller must validate the resulting state before installing the edit.
pub fn prepare_freeze_group_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    panels: &[String],
    freeze: bool,
) -> Result<(Edit, State), String> {
    use crate::garment::pins::{
        FrozenPanel, MAX_PIN_TARGETS, MaterialPinTarget, topology_fingerprint,
    };
    let ids: std::collections::BTreeSet<_> = panels.iter().collect();
    if ids.is_empty() || ids.len() > MAX_PANELS || ids.len() != panels.len() {
        return Err(format!(
            "Select 1..{MAX_PANELS} distinct panels for group freeze"
        ));
    }
    validate_pin_source(source, compiled, state)?;
    if compiled
        .mesh
        .pins
        .iter()
        .zip(&state.x)
        .any(|(pin, x)| pin.is_some_and(|target| target.distance(*x) > 1e-10))
    {
        return Err("Current state disagrees with existing pin targets".into());
    }
    let mut total_targets = source
        .frozen_panels
        .iter()
        .map(|p| p.targets.len())
        .sum::<usize>();
    let mut total_panels = source.frozen_panels.len();
    for id in &ids {
        let panel = compiled
            .panels
            .iter()
            .find(|panel| &panel.id == *id)
            .ok_or("Select existing panels for group freeze")?;
        if freeze
            && !source
                .frozen_panels
                .iter()
                .any(|frozen| &frozen.panel == *id)
        {
            total_targets = total_targets
                .checked_add(panel.vertices.len())
                .ok_or("Too many frozen targets")?;
            total_panels += 1;
            if total_targets > MAX_PIN_TARGETS || total_panels > MAX_PANELS {
                return Err("Too many frozen targets or panels".into());
            }
        }
    }
    let mut template = source.clone();
    if freeze {
        for panel in ids {
            if template
                .frozen_panels
                .iter()
                .any(|frozen| &frozen.panel == panel)
            {
                continue;
            }
            let captured = capture_panel_targets(compiled, state, panel, None)?;
            template.frozen_panels.push(FrozenPanel {
                panel: panel.clone(),
                topology: topology_fingerprint(compiled, panel)?,
                targets: captured
                    .into_iter()
                    .map(|(uv, world)| MaterialPinTarget {
                        panel: panel.clone(),
                        uv,
                        world,
                    })
                    .collect(),
            });
            template.version = 2;
        }
    } else {
        template
            .frozen_panels
            .retain(|frozen| !ids.contains(&frozen.panel));
    }
    let garment = template.compile()?;
    let edit = Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: panels.first().cloned(),
        new_point: None,
        dropped_archived_seams: 0,
    };
    let next = edit.state_after(compiled, state);
    Ok((edit, next))
}

/// Deactivate panels (they stay where they are now and no cloth collides with them; with
/// `sewing` their seams are left out as well) or activate them again, where they are. One
/// edit for the whole group; frozen panels must be released first.
pub fn prepare_deactivate_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    panels: &[String],
    deactivate: bool,
    sewing: bool,
) -> Result<(Edit, State), String> {
    use crate::garment::pins::{DeactivatedPanel, MaterialPinTarget, topology_fingerprint};
    let ids: std::collections::BTreeSet<_> = panels.iter().collect();
    if ids.is_empty() || ids.len() > MAX_PANELS || ids.len() != panels.len() {
        return Err(format!("Select 1..{MAX_PANELS} distinct pieces"));
    }
    validate_pin_source(source, compiled, state)?;
    let mut template = source.clone();
    if deactivate {
        for panel in &ids {
            if source.frozen_panels.iter().any(|f| &f.panel == *panel) {
                return Err("Unfreeze the piece before deactivating it".into());
            }
            template.deactivated_panels.retain(|d| &d.panel != *panel);
            let captured = capture_panel_targets(compiled, state, panel, None)?;
            template.deactivated_panels.push(DeactivatedPanel {
                panel: (*panel).clone(),
                topology: topology_fingerprint(compiled, panel)?,
                targets: captured
                    .into_iter()
                    .map(|(uv, world)| MaterialPinTarget {
                        panel: (*panel).clone(),
                        uv,
                        world,
                    })
                    .collect(),
                sewing,
            });
        }
        template.version = 2;
    } else {
        let before = template.deactivated_panels.len();
        template
            .deactivated_panels
            .retain(|d| !ids.contains(&d.panel));
        if template.deactivated_panels.len() == before {
            return Err("Those pieces are active already".into());
        }
    }
    let garment = template.compile()?;
    let edit = Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: panels.first().cloned(),
        new_point: None,
        dropped_archived_seams: 0,
    };
    let next = edit.state_after(compiled, state);
    Ok((edit, next))
}

/// Solidify pieces in their current 3D shape (they keep it while moving and colliding as a
/// whole) or release them, as one undo step. Returns the edit and the state to install.
pub fn prepare_solidify_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    panels: &[String],
    solidify: bool,
) -> Result<(Edit, State), String> {
    use crate::garment::pins::{FrozenPanel, MaterialPinTarget, topology_fingerprint};
    let ids: std::collections::BTreeSet<_> = panels.iter().collect();
    if ids.is_empty() || ids.len() > MAX_PANELS || ids.len() != panels.len() {
        return Err(format!("Select 1..{MAX_PANELS} distinct pieces"));
    }
    validate_pin_source(source, compiled, state)?;
    let mut template = source.clone();
    if solidify {
        for panel in &ids {
            if source.frozen_panels.iter().any(|f| &f.panel == *panel)
                || source.deactivated_panels.iter().any(|d| &d.panel == *panel)
            {
                return Err("Unfreeze or activate the piece before solidifying it".into());
            }
            template.solidified_panels.retain(|s| &s.panel != *panel);
            let captured = capture_panel_targets(compiled, state, panel, None)?;
            template.solidified_panels.push(FrozenPanel {
                panel: (*panel).clone(),
                topology: topology_fingerprint(compiled, panel)?,
                targets: captured
                    .into_iter()
                    .map(|(uv, world)| MaterialPinTarget {
                        panel: (*panel).clone(),
                        uv,
                        world,
                    })
                    .collect(),
            });
        }
        template.version = 2;
    } else {
        let before = template.solidified_panels.len();
        template
            .solidified_panels
            .retain(|s| !ids.contains(&s.panel));
        if template.solidified_panels.len() == before {
            return Err("Those pieces are not solidified".into());
        }
    }
    let garment = template.compile()?;
    let edit = Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: panels.first().cloned(),
        new_point: None,
        dropped_archived_seams: 0,
    };
    let next = edit.state_after(compiled, state);
    Ok((edit, next))
}

/// Fasten every button to the nearest buttonhole on another piece (by where they are now in
/// 3D), as tacks, or unfasten them all (`fasten: false`). One undo step.
pub fn prepare_fasten_edit(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    fasten: bool,
) -> Result<Edit, String> {
    use crate::garment::{
        template::{FASTEN_PREFIX, Tack, TackPoint},
        trims::TrimKind,
    };
    let mut template = source.clone();
    template.tacks.retain(|t| !t.id.starts_with(FASTEN_PREFIX));
    if fasten {
        let world = |panel: &str, uv: glam::DVec2| {
            compiled.material_point(panel, uv).map(|terms| {
                terms
                    .iter()
                    .map(|(v, w)| state.x[*v] * *w)
                    .sum::<glam::DVec3>()
            })
        };
        let holes: Vec<_> = source
            .trims
            .iter()
            .filter_map(|t| match &t.kind {
                TrimKind::Buttonhole { start_m, end_m, .. } => {
                    let uv = (*start_m + *end_m) * 0.5;
                    Some((t, uv, world(&t.panel_id, uv)?))
                }
                _ => None,
            })
            .collect();
        let mut used = std::collections::BTreeSet::new();
        for button in &source.trims {
            let TrimKind::Button { center_m, .. } = &button.kind else {
                continue;
            };
            let Some(at) = world(&button.panel_id, *center_m) else {
                continue;
            };
            let nearest = holes
                .iter()
                .filter(|(hole, ..)| hole.panel_id != button.panel_id && !used.contains(&hole.id))
                .min_by(|a, b| a.2.distance(at).total_cmp(&b.2.distance(at)));
            if let Some((hole, uv, _)) = nearest {
                used.insert(hole.id.clone());
                template.tacks.push(Tack {
                    id: format!("{FASTEN_PREFIX}{}:{}", button.id, hole.id),
                    a: TackPoint {
                        panel: button.panel_id.clone(),
                        uv: *center_m,
                    },
                    b: TackPoint {
                        panel: hole.panel_id.clone(),
                        uv: *uv,
                    },
                });
            }
        }
        if !template
            .tacks
            .iter()
            .any(|t| t.id.starts_with(FASTEN_PREFIX))
        {
            return Err("No button has a buttonhole on another piece to fasten to".into());
        }
    } else if template.tacks.len() == source.tacks.len() {
        return Err("No buttons are fastened".into());
    }
    let garment = template.compile()?;
    Ok(Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected: None,
        new_point: None,
        dropped_archived_seams: 0,
    })
}

/// Capture world targets without editing a document or applying constraints.
/// `None` captures the complete panel; a selection contains exact material UVs
/// obtained from its compiled mesh (not arbitrary coordinates or mesh indices).
/// Call only on an explicit action: validation recompiles the source once.
pub fn capture_pin_targets(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
    panel: &str,
    selected_uvs: Option<&[DVec2]>,
) -> Result<Vec<(DVec2, DVec3)>, String> {
    validate_pin_source(source, compiled, state)?;
    capture_panel_targets(compiled, state, panel, selected_uvs)
}

fn validate_pin_source(
    source: &GarmentTemplate,
    compiled: &CompiledGarment,
    state: &State,
) -> Result<(), String> {
    let n = compiled.mesh.uv.len();
    if state.x.len() != n
        || state.v.len() != n
        || !state.time.is_finite()
        || state.x.iter().chain(&state.v).any(|v| !v.is_finite())
    {
        return Err("Pin capture requires a finite state matching the compiled garment".into());
    }
    let fresh = source.compile()?;
    if fresh.mesh.uv != compiled.mesh.uv
        || fresh.initial_state.x != compiled.initial_state.x
        || fresh.mesh.pins != compiled.mesh.pins
        || fresh.arrangement_positions != compiled.arrangement_positions
        || fresh.legacy_pins != compiled.legacy_pins
        || fresh.authored_holds != compiled.authored_holds
        || !fresh.mesh.triangles.iter().map(|t| t.vertices).eq(compiled
            .mesh
            .triangles
            .iter()
            .map(|t| t.vertices))
        || !fresh
            .panels
            .iter()
            .map(|p| (&p.id, &p.vertices))
            .eq(compiled.panels.iter().map(|p| (&p.id, &p.vertices)))
    {
        return Err("Pin capture source is stale; rebuild the garment before capturing".into());
    }
    Ok(())
}

fn pin_uv_key(uv: DVec2) -> [u64; 2] {
    [uv.x, uv.y].map(|v| if v == 0. { 0 } else { v.to_bits() })
}

/// The caller has already checked source freshness and state dimensions.
fn capture_panel_targets(
    compiled: &CompiledGarment,
    state: &State,
    panel: &str,
    selected_uvs: Option<&[DVec2]>,
) -> Result<Vec<(DVec2, DVec3)>, String> {
    const MAX_TARGETS: usize = 65_536;
    let range = compiled
        .panels
        .iter()
        .find(|p| p.id == panel)
        .ok_or("Select an existing panel for pin capture")?
        .vertices
        .clone();
    let count = selected_uvs.map_or(range.len(), <[DVec2]>::len);
    if count == 0 || count > MAX_TARGETS {
        return Err("Capture between 1 and 65536 material targets at a time".into());
    }
    // Canonicalize signed zero. Other values are exact compiled coordinates;
    // no nearest-vertex fallback may silently move a requested attachment.
    let key = pin_uv_key;
    let mut vertices = std::collections::BTreeMap::new();
    for i in range.clone() {
        let uv = compiled.mesh.uv[i];
        if !uv.is_finite() || vertices.insert(key(uv), i).is_some() {
            return Err("Panel contains ambiguous material vertices".into());
        }
    }
    let mut used = std::collections::BTreeSet::new();
    let ids = if let Some(points) = selected_uvs {
        points
            .iter()
            .map(|uv| {
                if !uv.is_finite() || !used.insert(key(*uv)) {
                    return Err(
                        "Pin selection contains non-finite or duplicate coordinates".to_string()
                    );
                }
                vertices.get(&key(*uv)).copied().ok_or_else(|| {
                    "Pin selection must identify exact compiled material vertices".into()
                })
            })
            .collect::<Result<Vec<_>, String>>()?
    } else {
        range.collect()
    };
    Ok(ids
        .into_iter()
        .map(|i| (compiled.mesh.uv[i], state.x[i]))
        .collect())
}

pub fn layout(template: &GarmentTemplate, index: usize) -> DVec2 {
    template.panels[index].layout_2d.unwrap_or_else(|| {
        DVec2::new(
            template.panels[..index]
                .iter()
                .map(|p| p.pattern.width + 0.15)
                .sum(),
            0.,
        )
    })
}
/// Whether `panel` has a contour segment or internal line called `line` (a rectangle side
/// for rectangle pieces).
fn line_exists(t: &GarmentTemplate, panel: &str, line: &str) -> bool {
    t.panels
        .iter()
        .find(|p| p.id == panel)
        .is_some_and(|p| match &p.polygon {
            Some(poly) => {
                poly.edges.iter().any(|e| e == line) || poly.lines.iter().any(|l| l.id == line)
            }
            None => matches!(line, "top" | "right" | "bottom" | "left"),
        })
}

/// Drop the simulation settings of pieces, lines and seams an edit removed (a deleted piece
/// takes its layer, pressure, elastics, folds and tacks with it; a deleted seam its fold), so
/// the edit is not refused for pointing at them.
pub fn prune_simulation_settings(template: &mut GarmentTemplate) {
    let panels: std::collections::BTreeSet<String> =
        template.panels.iter().map(|p| p.id.clone()).collect();
    template
        .deactivated_panels
        .retain(|d| panels.contains(&d.panel));
    template
        .solidified_panels
        .retain(|s| panels.contains(&s.panel));
    template
        .strengthened_panels
        .retain(|id| panels.contains(id));
    template.panel_layers.retain(|id, _| panels.contains(id));
    template.panel_pressure.retain(|id, _| panels.contains(id));
    template.panel_shrink.retain(|id, _| panels.contains(id));
    template.flipped_panels.retain(|id| panels.contains(id));
    template
        .tacks
        .retain(|t| panels.contains(&t.a.panel) && panels.contains(&t.b.panel));
    let springs: Vec<_> = template
        .line_springs
        .iter()
        .filter(|s| line_exists(template, &s.panel, &s.line))
        .cloned()
        .collect();
    template.line_springs = springs;
    let folds: Vec<_> = template
        .line_folds
        .iter()
        .filter(|f| line_exists(template, &f.panel, &f.line))
        .cloned()
        .collect();
    template.line_folds = folds;
    let seams: std::collections::BTreeSet<String> =
        template.seams.iter().map(|s| s.id.clone()).collect();
    template.seam_folds.retain(|id, _| seams.contains(id));
    template.seam_zippers.retain(|id, _| seams.contains(id));
    template.inactive_seams.retain(|id| seams.contains(id));
    template.seam_tears.retain(|id, _| seams.contains(id));
    template.seam_strengths.retain(|id, _| seams.contains(id));
    template.steam.retain(|s| panels.contains(&s.panel));
    template.texture_offsets.retain(|id, _| panels.contains(id));
    template.uv_layout.retain(|id, _| panels.contains(id));
}

/// Strip panel display names and canonicalize per-panel fabric identities into a
/// deterministic sequence holding each panel's resolved `FabricProperties`.
/// `CompiledGarment::compile` and `appearance::bind` depend only on each panel's
/// resolved `FabricProperties` and `grain_degrees`, never on `Panel.name`,
/// `Fabric.id`, or `Fabric.name`.
fn canonicalize_nonphysical_panel_metadata(t: &mut GarmentTemplate) {
    for p in &mut t.panels {
        p.name.clear();
    }
    let resolved: Option<Vec<FabricProperties>> = t
        .panels
        .iter()
        .map(|p| {
            t.fabrics
                .iter()
                .find(|f| f.id == p.fabric)
                .map(|f| f.properties.clone())
        })
        .collect();
    if let Some(resolved) = resolved {
        let mut canonical_fabrics = Vec::with_capacity(resolved.len());
        for (idx, (p, properties)) in t.panels.iter_mut().zip(resolved).enumerate() {
            let id = format!("panel_fabric_{idx}");
            p.fabric = id.clone();
            canonical_fabrics.push(Fabric {
                id,
                name: String::new(),
                properties,
                provenance: None,
            });
        }
        t.fabrics = canonical_fabrics;
    }
}

pub fn same_physics(a: &GarmentTemplate, b: &GarmentTemplate) -> bool {
    let without_layout = |t: &GarmentTemplate| {
        // What is simulated is the garment in the sizes on show, not its grading.
        let mut t = crate::garment::grading::apply::effective(t);
        t.mirror_links.clear();
        t.fabric_appearance.clear();
        t.graphics.clear();
        t.trims.clear();
        // Archived pieces are out of the simulation.
        t.archive.clear();
        // Board locks only filter 2D picking; flipping a piece's front only changes its look.
        t.locked_panels.clear();
        t.flipped_panels.clear();
        t.texture_offsets.clear();
        t.uv_layout.clear();
        // A breaking strength changes nothing in the compiled garment: only when the
        // simulation opens a tear.
        t.seam_strengths.clear();
        t.internal_lines_locked = false;
        // Pins held on to the avatar only move while an animation records.
        t.pins_attached = false;
        // A zipper's width is its look; closed all along, it sews like a plain seam.
        t.seam_zippers.retain(|_, z| z.closed < 1.);
        for z in t.seam_zippers.values_mut() {
            z.width_m = 0.;
        }
        for p in &mut t.panels {
            p.layout_2d = None;
            p.layout_rotation_degrees = 0.;
            // Cutting-room data (quantities, fold, category, notes) is never simulated.
            p.cutting = Default::default();
            // A required boundary length is a 2D specification, not rest
            // geometry: storing or clearing it must not invalidate the drape.
            if let Some(polygon) = p.polygon.as_mut() {
                polygon.target_lengths.clear();
                // Markings (seam allowance, corner treatments, notches) are draft
                // data too: adding, moving or deleting one never rebuilds the physical state.
                polygon.seam_allowances.clear();
                polygon.notches.clear();
                polygon.corner_treatments.clear();
            }
        }
        canonicalize_nonphysical_panel_metadata(&mut t);
        serde_json::to_vec(&t).unwrap()
    };
    without_layout(a) == without_layout(b)
}
/// A strict nonphysical draft change, distinct from other board edits: fabric
/// optics, graphics, trims, seams' breaking strengths, per-boundary seam
/// allowances/corner treatments/notches and pieces' cutting data. Installing one must not stop playback, bump the worker generation or
/// discard the drape.
pub fn only_appearance_changed(a: &GarmentTemplate, b: &GarmentTemplate) -> bool {
    let markings = |t: &GarmentTemplate| {
        t.panels
            .iter()
            .map(|p| {
                (
                    p.polygon.as_ref().map(|polygon| {
                        (
                            polygon.seam_allowances.clone(),
                            polygon.notches.clone(),
                            polygon.corner_treatments.clone(),
                        )
                    }),
                    p.cutting.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    if a.fabric_appearance == b.fabric_appearance
        && a.graphics == b.graphics
        && a.trims == b.trims
        && a.grading == b.grading
        && markings(a) == markings(b)
        && a.locked_panels == b.locked_panels
        && a.internal_lines_locked == b.internal_lines_locked
        && a.flipped_panels == b.flipped_panels
        && a.texture_offsets == b.texture_offsets
        && a.uv_layout == b.uv_layout
        && a.seam_strengths == b.seam_strengths
        && a.fabrics
            .iter()
            .map(|f| (&f.id, &f.name, &f.properties))
            .eq(b.fabrics.iter().map(|f| (&f.id, &f.name, &f.properties)))
        && a.panels
            .iter()
            .map(|p| (&p.name, &p.fabric))
            .eq(b.panels.iter().map(|p| (&p.name, &p.fabric)))
    {
        return false;
    }
    let strip = |source: &GarmentTemplate| {
        // A grading change that leaves the sizes on show as they were is draft data.
        let mut t = crate::garment::grading::apply::effective(source);
        t.fabric_appearance.clear();
        t.graphics.clear();
        t.trims.clear();
        t.locked_panels.clear();
        t.internal_lines_locked = false;
        t.flipped_panels.clear();
        t.texture_offsets.clear();
        t.uv_layout.clear();
        t.seam_strengths.clear();
        for p in &mut t.panels {
            p.cutting = Default::default();
            if let Some(polygon) = p.polygon.as_mut() {
                polygon.seam_allowances.clear();
                polygon.notches.clear();
                polygon.corner_treatments.clear();
            }
        }
        canonicalize_nonphysical_panel_metadata(&mut t);
        serde_json::to_vec(&t).unwrap()
    };
    strip(a) == strip(b)
}

/// Ignore only reviewed nonphysical polygon metadata. Unknown fields remain in
/// the comparison so future geometry extensions fail closed by default.
fn strip_graphic_frame_metadata(polygon: &mut serde_json::Value) {
    if let Some(fields) = polygon.as_object_mut() {
        for key in [
            "subdivisions",
            "meshing",
            "target_lengths",
            "seam_allowances",
            "notches",
            "corner_treatments",
            // The independently reviewed #1 proposal uses annotations for
            // text-only draft notes; they do not alter the material contour.
            "annotations",
            // Internal lines and holes lie inside the outline: drawing, editing or cutting
            // them leaves every material coordinate where it was.
            "lines",
            "holes",
        ] {
            fields.remove(key);
        }
    }
}

fn graphic_material_frame(panel: &Panel) -> Result<Vec<u8>, String> {
    let mut polygon = serde_json::to_value(&panel.polygon).map_err(|e| e.to_string())?;
    strip_graphic_frame_metadata(&mut polygon);
    serde_json::to_vec(&(panel.pattern.width, panel.pattern.height, polygon))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod graphic_frame_tests {
    use super::*;
    #[test]
    fn only_reviewed_nonphysical_fields_are_ignored() {
        let mut polygon = serde_json::json!({"points": [[0, 0]], "meshing": {}, "subdivisions": 1,
            "target_lengths": {}, "seam_allowances": {"edge": 0.01}, "notches": {"edge": []},
            "annotations": [{"text": "front", "position": [0.1, 0.2]}],
            "lines": [{"id": "dart"}], "holes": [{"edges": ["eyelet"]}],
            "free_curve_points": {"edge": [[0.3, 0.4]]}, "future_geometry": [1, 2]});
        strip_graphic_frame_metadata(&mut polygon);
        assert_eq!(
            polygon,
            serde_json::json!({"points": [[0, 0]], "free_curve_points": {"edge": [[0.3, 0.4]]}, "future_geometry": [1, 2]})
        );
    }
}
pub fn rotate_2d(p: DVec2, degrees: f64) -> DVec2 {
    let (s, c) = degrees.to_radians().sin_cos();
    DVec2::new(c * p.x - s * p.y, s * p.x + c * p.y)
}
fn normalize(panel: &mut Panel) {
    let _ = normalize_with_shift(panel);
}

fn normalize_with_shift(panel: &mut Panel) -> DVec2 {
    let poly = panel.polygon.as_mut().unwrap();
    let lo = poly
        .points
        .iter()
        .chain(poly.curves.values().flatten())
        .copied()
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let hi = poly
        .points
        .iter()
        .chain(poly.curves.values().flatten())
        .copied()
        .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
    poly.translate_material(-lo);
    for p in &mut panel.pin_points {
        *p -= lo;
    }
    panel.layout_2d =
        Some(panel.layout_2d.unwrap_or_default() + rotate_2d(lo, panel.layout_rotation_degrees));
    panel.placement.translation = panel.placement.transform(DVec3::new(lo.x, -lo.y, 0.));
    panel.pattern.width = (hi - lo).x;
    panel.pattern.height = (hi - lo).y;
    -lo
}

/// Exact rectangle resize. The four corners are assigned the requested
/// coordinates directly instead of being scaled, so 400 x 600 mm stays exactly
/// 0.4 x 0.6 m in memory and through a JSON round trip. Only an axis-aligned
/// four-corner contour can carry an exact numeric size; a curved or general
/// polygon keeps its shape and is resized by editing its points.
fn resize_rectangle(panel: &mut Panel, width: f64, height: f64) -> Result<(), String> {
    const TOL: f64 = 1e-9;
    let touches = match panel.polygon.as_ref() {
        Some(poly) if !poly.lines.is_empty() => {
            shapes::capture_outline_touches(poly, |_| true, true)?
        }
        _ => Vec::new(),
    };
    let polygon = panel
        .polygon
        .as_mut()
        .ok_or("This panel has no editable contour")?;
    if polygon.points.len() != 4 || !polygon.curves.is_empty() {
        return Err("Exact dimensions require a four-corner rectangle".into());
    }
    let lo = polygon
        .points
        .iter()
        .copied()
        .fold(DVec2::splat(f64::INFINITY), DVec2::min);
    let hi = polygon
        .points
        .iter()
        .copied()
        .fold(DVec2::splat(f64::NEG_INFINITY), DVec2::max);
    if hi.x - lo.x <= TOL || hi.y - lo.y <= TOL {
        return Err("Exact dimensions require a non-degenerate rectangle".into());
    }
    let on_axis =
        |value: f64, low: f64, high: f64| (value - low).abs() < TOL || (value - high).abs() < TOL;
    if !polygon
        .points
        .iter()
        .all(|p| on_axis(p.x, lo.x, hi.x) && on_axis(p.y, lo.y, hi.y))
    {
        return Err("Exact dimensions require an axis-aligned four-corner rectangle".into());
    }
    let mid = (lo + hi) * 0.5;
    let snapped = |p: DVec2| {
        DVec2::new(
            if p.x <= mid.x { 0. } else { width },
            if p.y <= mid.y { 0. } else { height },
        )
    };
    for p in &mut polygon.points {
        *p = snapped(*p);
    }
    let scale = DVec2::new(width, height) / (hi - lo);
    for hole in &mut polygon.holes {
        for point in &mut hole.points {
            *point = (*point - lo) * scale;
        }
    }
    for line in &mut polygon.lines {
        for point in &mut line.points {
            *point = (*point - lo) * scale;
        }
        for tangent in &mut line.tangents {
            *tangent *= scale;
        }
    }
    for point in &mut panel.pin_points {
        *point = (*point - lo) * scale;
    }
    if let Some(poly) = panel.polygon.as_mut() {
        let scaled_touches: Vec<shapes::OutlineTouch> = touches
            .into_iter()
            .map(|mut t| {
                t.old_pos = (t.old_pos - lo) * scale;
                t
            })
            .collect();
        reattach_edited_outline_touches(poly, &scaled_touches, DVec2::ZERO, None)?;
        validate_panel_lines_named(poly, &[])?;
    }
    Ok(())
}

fn unused_id(prefix: &str, ids: impl Iterator<Item = String>) -> String {
    let ids: std::collections::BTreeSet<_> = ids.collect();
    (1..)
        .map(|i| format!("{prefix}_{i}"))
        .find(|s| !ids.contains(s))
        .unwrap()
}

pub(super) fn unused_panel_id(template: &GarmentTemplate) -> String {
    unused_id("panel", template.reserved_panel_ids().into_iter())
}

/// Prune archived crossing seams (and their five per-seam setting maps) matching `drop_seam`,
/// so in-place boundary edits on surviving board pieces never leave stale references in
/// `template.archive` that would misattach or fail on `RestoreArchived`.
pub(super) fn prune_archived_seams(
    template: &mut GarmentTemplate,
    drop_seam: impl Fn(&SeamSpec) -> bool,
) {
    for entry in &mut template.archive {
        let mut removed = Vec::new();
        entry.seams.retain(|s| {
            if drop_seam(s) {
                removed.push(s.id.clone());
                false
            } else {
                true
            }
        });
        for id in removed {
            entry.seam_folds.remove(&id);
            entry.seam_zippers.remove(&id);
            entry.seam_tears.remove(&id);
            entry.seam_strengths.remove(&id);
            entry.inactive_seams.remove(&id);
        }
    }
}

/// Return `panel` together with any linked mirror partners in `template.mirror_links`
/// whose polygon `linked::synchronize` overwrites whenever `panel`'s polygon changes.
pub(super) fn panel_and_mirror_partners(template: &GarmentTemplate, panel: &str) -> Vec<String> {
    let mut ids = vec![panel.to_string()];
    for link in &template.mirror_links {
        if link.a == panel && !ids.iter().any(|id| id == &link.b) {
            ids.push(link.b.clone());
        } else if link.b == panel && !ids.iter().any(|id| id == &link.a) {
            ids.push(link.a.clone());
        }
    }
    ids
}

/// Prune archived crossing seams referencing any named boundary in `edges` on `panel` or its
/// linked mirror partners (keeping archived seams on untouched boundaries intact).
pub(super) fn prune_archived_boundaries(
    template: &mut GarmentTemplate,
    panel: &str,
    edges: &[String],
) {
    if edges.is_empty() {
        return;
    }
    let panels = panel_and_mirror_partners(template, panel);
    prune_archived_seams(template, |s| {
        s.references().any(|r| {
            panels.iter().any(|p| p == &r.panel)
                && r.edge.as_ref().is_some_and(|e| edges.contains(e))
        })
    });
}

/// Millimetres to metres. Division by 1000 is correctly rounded, so 400 mm is
/// the exact f64 0.4; `mm * 0.001` is not.
pub fn mm_to_m(mm: f64) -> f64 {
    mm / 1000.0
}
/// Metres to millimetres. For readouts only; never feed this back into the model.
pub fn m_to_mm(metres: f64) -> f64 {
    metres * 1000.0
}
/// Sampled rest arclength of one named boundary in metres, using the same
/// sampling as the mesher and the seam compiler.
pub fn edge_length(polygon: &PolygonPattern, edge: &str) -> Result<f64, String> {
    let index = polygon
        .edges
        .iter()
        .position(|name| name == edge)
        .ok_or("Boundary not found")?;
    Ok(polygon
        .edge_points(index)?
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum())
}
/// Signed deviation of a measured length from a target, in millimetres.
pub fn deviation_mm(measured_m: f64, target_m: f64) -> f64 {
    m_to_mm(measured_m - target_m)
}

/// Keep material pin points attached to the contour anchors they coincide with.
fn follow_pins(panel: &mut Panel, moved: &[(usize, DVec2)]) {
    let Some(polygon) = panel.polygon.as_ref() else {
        return;
    };
    let deltas: Vec<(DVec2, DVec2)> = moved
        .iter()
        .map(|(index, before)| (*before, polygon.points[*index] - *before))
        .collect();
    for pin in &mut panel.pin_points {
        for (before, delta) in &deltas {
            if pin.distance(*before) < 1e-9 {
                *pin += *delta;
                break;
            }
        }
    }
}

/// Assign new local coordinates to contour anchors. The selection is deduplicated
/// and validated; absolute coordinates are assigned directly, so no rounding is
/// introduced for a typed position.
/// Write every panel's derived board origin into `layout_2d`, so changing one panel's extent
/// never shifts the implicit layout of the panels after it.
fn freeze_layouts(template: &mut GarmentTemplate) {
    let origins: Vec<_> = (0..template.panels.len())
        .map(|i| layout(template, i))
        .collect();
    for (p, origin) in template.panels.iter_mut().zip(origins) {
        p.layout_2d = Some(origin);
    }
}

fn panel_index(template: &GarmentTemplate, id: &str) -> Result<usize, String> {
    template
        .panels
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| "Panel not found".to_string())
}

/// Shared line-validity check naming any internal line that collapsed, doubled back, or
/// self-intersected after an outline edit, plus full `validate_for_build` wrapping `touched_lines`.
fn validate_panel_lines_named(
    after: &PolygonPattern,
    touched_lines: &[String],
) -> Result<(), String> {
    for line in &after.lines {
        let samples = line
            .samples()
            .map_err(|e| format!("Boundary edit breaks internal line '{}': {e}", line.id))?;
        let check_pts = if line.closed {
            &samples[..samples.len().saturating_sub(1)]
        } else {
            &samples[..]
        };
        if let Err(e) = crate::garment::domain::simple(check_pts, line.closed) {
            return Err(format!(
                "Boundary edit breaks internal line '{}': {e}",
                line.id
            ));
        }
    }
    if !touched_lines.is_empty()
        && let Err(e) = after.validate_for_build()
    {
        let named_touched: Vec<&String> = touched_lines
            .iter()
            .filter(|n| e.contains(&format!("'{n}'")))
            .collect();
        if !named_touched.is_empty() {
            let names = named_touched
                .into_iter()
                .map(|n| format!("'{n}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("Boundary edit breaks internal line {names}: {e}"));
        }
        // If `validate_for_build` does not name any of `touched_lines`, return `e` directly
        // rather than blaming cleanly re-attached internal lines for unrelated outline, hole,
        // notch, budget, or other-line failures (per-line `samples()` and `domain::simple`
        // failures were already caught above with `line.id`).
        return Err(e);
    }
    Ok(())
}

/// Shared outer-edge re-attachment gateway for all commands that preserve boundary identity
/// (mapping `(edge, fraction) -> Option<(target_edge, target_fraction)>`).
fn reattach_edited_edges_with_map(
    after: &mut PolygonPattern,
    attachments: &[shapes::EdgeTouchAttachment],
    map_edge: impl Fn(&str, f64) -> Option<(String, f64)>,
    skip_point: impl Fn(&str, usize) -> bool,
) -> Result<(), String> {
    if attachments.is_empty() {
        return Ok(());
    }
    let moved_lines = shapes::reattach_edge_attachments(after, attachments, map_edge, skip_point)?;
    validate_panel_lines_named(after, &moved_lines)
}

/// Re-attach internal-line points captured on `before` onto `after` after an intentional boundary
/// edit, refusing with a clear message naming the line(s) if the resulting geometry breaks them.
fn reattach_edited_edges(
    after: &mut PolygonPattern,
    attachments: &[shapes::EdgeTouchAttachment],
    skip_point: impl Fn(&str, usize) -> bool,
) -> Result<(), String> {
    reattach_edited_edges_with_map(
        after,
        attachments,
        |e, f| Some((e.to_string(), f)),
        skip_point,
    )
}

/// Shared outline-level re-attachment gateway for commands that delete/merge outer edges or
/// simplify internal lines (`CleanUpPoints`, `OptimizeCurvePoints`, `Dimensions`).
fn reattach_edited_outline_touches(
    after: &mut PolygonPattern,
    touches: &[shapes::OutlineTouch],
    shift: DVec2,
    max_snap_dist: Option<f64>,
) -> Result<(), String> {
    if touches.is_empty() {
        return Ok(());
    }
    let moved_lines = shapes::reattach_outline_touches(after, touches, shift, max_snap_dist)?;
    validate_panel_lines_named(after, &moved_lines)
}

/// Scale a panel in material coordinates, normalize its bounds, and re-attach any internal-line
/// points that touched curved outer edges before scaling (by boundary identity + material
/// arclength). Panels without curved edges and lines not touching curved edges stay bit-identical.
fn scale_panel_and_normalize(panel: &mut Panel, pivot: DVec2, scale: DVec2) -> Result<(), String> {
    let curved_att = match panel.polygon.as_ref() {
        Some(poly) if !poly.curves.is_empty() && !poly.lines.is_empty() => {
            shapes::capture_edge_attachments(poly, |e| poly.curves.contains_key(e), false)?
        }
        _ => Vec::new(),
    };
    arrange2d::scale_panel_material(panel, pivot, scale)?;
    normalize(panel);
    if let Some(poly) = panel.polygon.as_mut() {
        if !curved_att.is_empty() {
            if (scale.x - scale.y).abs() <= 1e-12 {
                reattach_edited_edges(poly, &curved_att, |_, _| false)?;
            } else {
                let moved_lines = shapes::reattach_edge_attachments_projected(poly, &curved_att)?;
                validate_panel_lines_named(poly, &moved_lines)?;
            }
        } else if !poly.lines.is_empty() {
            validate_panel_lines_named(poly, &[])?;
        }
    }
    Ok(())
}

/// Move contour anchors and adjacent curve handles without re-attaching touching internal lines
/// (used by callers like `SetLength` and `StyleLine::scales` that also adjust the edge's own
/// Bézier handles before running the shared re-attachment once).
fn remap_anchors_raw(
    panel: &mut Panel,
    indices: &[usize],
    map: impl Fn(DVec2) -> DVec2,
) -> Result<(), String> {
    let count = panel
        .polygon
        .as_ref()
        .ok_or("This panel has no editable contour")?
        .points
        .len();
    let mut unique = indices.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.is_empty() {
        return Err("Select at least one point".into());
    }
    if unique.iter().any(|index| *index >= count) {
        return Err("Point index out of range".into());
    }
    let before: Vec<DVec2> = {
        let polygon = panel
            .polygon
            .as_ref()
            .ok_or("This panel has no editable contour")?;
        unique.iter().map(|index| polygon.points[*index]).collect()
    };
    let after: Vec<DVec2> = before.iter().map(|point| map(*point)).collect();
    if let Some(polygon) = panel.polygon.as_mut() {
        for ((index, position), old) in unique.iter().zip(&after).zip(&before) {
            let delta = *position - *old;
            polygon.points[*index] = *position;
            if let Some(controls) = polygon.curves.get_mut(&polygon.edges[*index]) {
                controls[0] += delta;
            }
            let previous = (*index + count - 1) % count;
            if let Some(controls) = polygon.curves.get_mut(&polygon.edges[previous]) {
                controls[1] += delta;
            }
        }
    }
    let moved: Vec<(usize, DVec2)> = unique.into_iter().zip(before).collect();
    follow_pins(panel, &moved);
    Ok(())
}

fn remap_anchors(
    panel: &mut Panel,
    indices: &[usize],
    map: impl Fn(DVec2) -> DVec2,
) -> Result<(), String> {
    let count = panel
        .polygon
        .as_ref()
        .ok_or("This panel has no editable contour")?
        .points
        .len();
    let mut unique = indices.to_vec();
    unique.sort_unstable();
    unique.dedup();
    if unique.is_empty() {
        return Err("Select at least one point".into());
    }
    if unique.iter().any(|index| *index >= count) {
        return Err("Point index out of range".into());
    }
    let attachments = {
        let polygon = panel
            .polygon
            .as_ref()
            .ok_or("This panel has no editable contour")?;
        let mut changed_edges = std::collections::BTreeSet::new();
        for &index in &unique {
            changed_edges.insert(polygon.edges[index].clone());
            changed_edges.insert(polygon.edges[(index + count - 1) % count].clone());
        }
        shapes::capture_edge_attachments(polygon, |e| changed_edges.contains(e), true)?
    };
    remap_anchors_raw(panel, &unique, map)?;
    if let Some(polygon) = panel.polygon.as_mut() {
        reattach_edited_edges(polygon, &attachments, |_, _| false)?;
    }
    Ok(())
}

/// Deterministic successor name for the second half of a split boundary. The
/// first half keeps the existing name, so no unrelated identifier changes.
fn split_edge_name(edges: &[String], base: &str) -> String {
    let prefix: String = base.chars().take(60).collect();
    (2..)
        .map(|suffix| format!("{prefix}_{suffix}"))
        .find(|candidate| !edges.iter().any(|name| name == candidate))
        .expect("a free split name exists")
}

/// de Casteljau split: the two cubics that together reproduce the input exactly.
fn split_cubic(cubic: [DVec2; 4], t: f64) -> ([DVec2; 4], [DVec2; 4]) {
    let p01 = cubic[0].lerp(cubic[1], t);
    let p12 = cubic[1].lerp(cubic[2], t);
    let p23 = cubic[2].lerp(cubic[3], t);
    let p012 = p01.lerp(p12, t);
    let p123 = p12.lerp(p23, t);
    let middle = p012.lerp(p123, t);
    ([cubic[0], p01, p012, middle], [middle, p123, p23, cubic[3]])
}

/// Cubic parameter whose sampled arclength from the curve start is `at_m`. Any
/// parameter splits a cubic exactly; bisection only chooses where the point lands.
fn parameter_at_arclength(cubic: [DVec2; 4], at_m: f64) -> Result<f64, String> {
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..48 {
        let middle = (low + high) * 0.5;
        let (left, _) = split_cubic(cubic, middle);
        let length: f64 = curves::flatten(left, curves::FLATNESS_M)?
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum();
        if length < at_m {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok((low + high) * 0.5)
}

/// Whether a seam references one named boundary of a panel.
/// Boundaries of panel `index` whose points must stay: used by seams, or carrying a target
/// length, a seam allowance or notches.
fn protected_boundaries(template: &GarmentTemplate, index: usize) -> Vec<String> {
    let panel = &template.panels[index];
    panel
        .polygon
        .as_ref()
        .map(|p| {
            p.edges
                .iter()
                .filter(|e| {
                    seam_uses(template, &panel.id, e)
                        || p.target_lengths.contains_key(*e)
                        || p.seam_allowances.contains_key(*e)
                        || p.notches.contains_key(*e)
                        || p.corner_treatments.contains_key(*e)
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// The smallest share of a panel's curve points that keeps its outline within `tolerance_m`
/// of the current one: the starting value for [`Command::OptimizeCurvePoints`].
pub fn suggested_curve_ratio(
    template: &GarmentTemplate,
    panel: &str,
    tolerance_m: f64,
) -> Result<f64, String> {
    let index = panel_index(template, panel)?;
    let kept = protected_boundaries(template, index);
    let polygon = template.panels[index]
        .polygon
        .as_ref()
        .ok_or("This panel has no editable contour")?;
    crate::garment::curvefit::suggest_ratio(polygon, |e| kept.iter().any(|k| k == e), tolerance_m)
}

/// Farthest a point may lie off the line through its neighbours for removing it to keep the
/// boundary straight and its sewn length, metres.
const STRAIGHT_JOIN_M: f64 = 1e-6;
/// Farthest two curves may be from the halves of one cubic for removing the point between them
/// to keep the curve, metres: the flattening tolerance.
const CURVE_JOIN_M: f64 = curves::FLATNESS_M;

/// Where a notch rule goes when its notch moved: the notch on `old_edge` at the rule's place
/// (within the grading's match tolerance), as recorded `(old at, new edge, new at)`.
fn moved_notch(
    moved: &[(f64, String, f64)],
    old_edge: &str,
    edge: &str,
    at: f64,
) -> Option<(String, f64)> {
    if edge != old_edge {
        return None;
    }
    moved
        .iter()
        .find(|(old, _, _)| (old - at).abs() <= crate::garment::grading::NOTCH_MATCH)
        .map(|(_, e, new)| (e.clone(), *new))
}

pub(super) fn seam_uses(template: &GarmentTemplate, panel: &str, edge: &str) -> bool {
    let panels = panel_and_mirror_partners(template, panel);
    template.seams.iter().any(|seam| {
        seam.references()
            .any(|r| panels.iter().any(|p| p == &r.panel) && r.edge.as_deref() == Some(edge))
    })
}

/// An error leaves the input byte-for-byte unchanged; no partial edit is visible.
/// Fit a stroke and close it explicitly with a straight edge when necessary.
/// Coordinates remain in board/material metres. Validation uses the same
/// sampled contour and mesher as committed panels, not the draped mesh.
pub fn freehand_contour(
    samples: &[DVec2],
    tolerance_m: f64,
    meshing: MeshingSettings,
) -> Result<PolygonPattern, String> {
    use crate::garment::freehand::{FitOptions, fit_freehand};
    let fitted = fit_freehand(
        samples,
        FitOptions {
            max_error_m: tolerance_m,
            max_segments: 63,
        },
    )
    .map_err(|error| format!("Cannot fit stroke: {error:?}"))?;
    let mut spans: Vec<_> = fitted.segments.iter().map(|s| s.controls).collect();
    let first = spans[0][0];
    let last = spans.last().unwrap()[3];
    if first != last {
        let delta = first - last;
        spans.push([last, last + delta / 3., last + delta * (2. / 3.), first]);
    }
    // A closed curve can have fewer than three spans; exact subdivision
    // supplies the polygon's required anchors without changing the curve.
    while spans.len() < 3 {
        let [a, b, c, d] = spans.remove(0);
        let (ab, bc, cd) = (a.lerp(b, 0.5), b.lerp(c, 0.5), c.lerp(d, 0.5));
        let (abc, bcd) = (ab.lerp(bc, 0.5), bc.lerp(cd, 0.5));
        let mid = abc.lerp(bcd, 0.5);
        spans.splice(0..0, [[a, ab, abc, mid], [mid, bcd, cd, d]]);
    }
    let mut area = 0.;
    for span in &spans {
        for pair in curves::flatten(*span, curves::FLATNESS_M)?.windows(2) {
            area += (pair[0] - first).perp_dot(pair[1] - first);
        }
    }
    if area < 0. {
        spans.reverse();
        for span in &mut spans {
            span.reverse();
        }
    }
    let polygon = PolygonPattern {
        points: spans.iter().map(|s| s[0]).collect(),
        edges: (1..=spans.len()).map(|i| format!("edge_{i}")).collect(),
        curves: spans
            .iter()
            .enumerate()
            .map(|(i, s)| (format!("edge_{}", i + 1), [s[1], s[2]]))
            .collect(),
        subdivisions: 0,
        meshing: Some(meshing),
        holes: vec![],
        lines: vec![],
        target_lengths: Default::default(),
        seam_allowances: Default::default(),
        notches: Default::default(),
        corner_treatments: Default::default(),
    };
    polygon.build(&crate::model::Material::default())?;
    Ok(polygon)
}

fn construction_corner<'a>(
    template: &'a GarmentTemplate,
    reference: &ConstructionRef,
) -> Result<(usize, usize, &'a PolygonPattern), String> {
    let panel = template
        .panels
        .iter()
        .position(|p| p.id == reference.panel)
        .ok_or("Construction panel no longer exists")?;
    let polygon = template.panels[panel]
        .polygon
        .as_ref()
        .ok_or("Construction requires an editable contour")?;
    let point = polygon
        .edges
        .iter()
        .position(|e| e == &reference.edge)
        .ok_or("Construction boundary no longer exists")?;
    polygon
        .points
        .get(point)
        .ok_or("Invalid construction corner")?;
    Ok((panel, point, polygon))
}

/// Preview in the target's local material frame. Board layout is used only to
/// relate two flat pieces; no 3D position or simulation state enters this operation.
pub fn constructed_point(
    template: &GarmentTemplate,
    target: &ConstructionRef,
    reference: &ConstructionRef,
    operation: PointConstruction,
) -> Result<DVec2, String> {
    use constructions::Line;
    let (ti, tk, target_poly) = construction_corner(template, target)?;
    let (ri, rk, reference_poly) = construction_corner(template, reference)?;
    if reference_poly.curves.contains_key(&reference.edge) {
        return Err(
            "Choose a straight reference edge; curved boundaries are not treated as lines".into(),
        );
    }
    let on_board = |i: usize, p| {
        layout(template, i) + rotate_2d(p, template.panels[i].layout_rotation_degrees)
    };
    let a = on_board(ri, reference_poly.points[rk]);
    let b = on_board(
        ri,
        reference_poly.points[(rk + 1) % reference_poly.points.len()],
    );
    let point = on_board(ti, target_poly.points[tk]);
    let line = Line::through(a, b).map_err(|e| e.to_string())?;
    let result = match operation {
        PointConstruction::Intersection(second) => {
            let (si, sk, poly) = construction_corner(template, &second)?;
            if poly.curves.contains_key(&second.edge) {
                return Err("Choose a straight second reference edge".into());
            }
            let c = on_board(si, poly.points[sk]);
            let d = on_board(si, poly.points[(sk + 1) % poly.points.len()]);
            Line::through(c, d).and_then(|other| line.intersection(other))
        }
        PointConstruction::Project => line.project(point),
        PointConstruction::Distance(distance) => line.point_at_distance_m(distance),
        PointConstruction::Perpendicular(offset) => {
            let direction = Line::through(DVec2::ZERO, b - a)
                .map_err(|e| e.to_string())?
                .point_at_distance_m(1.)
                .map_err(|e| e.to_string())?;
            let foot = line.project(point).map_err(|e| e.to_string())?;
            Line::through(DVec2::ZERO, DVec2::new(-direction.y, direction.x))
                .and_then(|normal| normal.point_at_distance_m(offset))
                .map(|delta| foot + delta)
        }
    }
    .map_err(|e| e.to_string())?;
    let local = rotate_2d(
        result - layout(template, ti),
        -template.panels[ti].layout_rotation_degrees,
    );
    if !local.is_finite() {
        return Err("Construction result must be finite".into());
    }
    Ok(local)
}

pub fn apply(source: &GarmentTemplate, command: Command) -> Result<Edit, String> {
    let held = |id: &str| {
        source.pin_targets.iter().any(|p| p.panel == id)
            || source.frozen_panels.iter().any(|p| p.panel == id)
    };
    let unsupported_hold_copy = match &command {
        Command::Duplicate { panel }
        | Command::LinkedMirror { panel, .. }
        | Command::Mirror { panel, .. }
        | Command::Place { panel, .. }
        | Command::Arrange { panel, .. }
        | Command::ScalePanel { panel, .. } => held(panel),
        Command::FitPieces { scales } => scales.iter().any(|(p, _)| held(p)),
        Command::PlaceGroup { panels, .. } => panels.iter().any(|p| held(p)),
        Command::Primitive { replace: true, .. } | Command::Polygon { replace: true, .. } => {
            !source.pin_targets.is_empty() || !source.frozen_panels.is_empty()
        }
        Command::Paste { clipboard, .. } => {
            // Clipboard target remapping is not implemented. Reject explicitly
            // instead of allowing the existing panel-only paste to drop holds.
            let value = serde_json::to_value(clipboard).map_err(|e| e.to_string())?;
            value["template"]["pin_targets"]
                .as_array()
                .is_some_and(|p| !p.is_empty())
                || value["template"]["frozen_panels"]
                    .as_array()
                    .is_some_and(|p| !p.is_empty())
        }
        _ => false,
    };
    if unsupported_hold_copy {
        return Err(
            "Release authored pins before copying, mirroring, replacing or arranging held panels"
                .into(),
        );
    }
    linked::check_command(source, &command)?;
    let deletes_panels = matches!(
        &command,
        Command::RemovePanel { .. } | Command::RemovePanels { .. }
    );
    // Topology edits move graphics and trims with the material themselves, or leave the
    // material frame where it was.
    let carries_markings = matches!(
        &command,
        Command::CutAndSew { .. }
            | Command::DiamondDart { .. }
            | Command::ExtendLine { .. }
            | Command::SplitLine { .. }
            | Command::Unfold { .. }
            | Command::MergeAlongSeam { .. }
            | Command::ReplaceOutline { .. }
            | Command::SlashSpread { .. }
    );
    let unsupported_graphic_mirror = match &command {
        Command::Mirror { panel, .. } | Command::LinkedMirror { panel, .. } => {
            source.graphics.iter().any(|g| &g.panel_id == panel)
        }
        _ => false,
    };
    if unsupported_graphic_mirror {
        return Err("Mirroring panels with graphics is not supported yet".into());
    }
    if matches!(&command, Command::LinkedMirror { panel, .. } if source.trims.iter().any(|t| &t.panel_id == panel))
    {
        return Err("Linked mirroring panels with trims is not supported yet".into());
    }
    // Only this command explicitly reflects the existing trim coordinates;
    // all other contour changes still go through the material-frame guard.
    let mirrored_trim_panel = match &command {
        Command::Mirror {
            panel,
            copy_side: None,
            ..
        } => Some(panel.clone()),
        _ => None,
    };
    if !source.trims.is_empty()
        && matches!(
            &command,
            Command::Primitive { replace: true, .. } | Command::Polygon { replace: true, .. }
        )
    {
        return Err("Remove trims before replacing the garment".into());
    }
    if !source.graphics.is_empty()
        && matches!(
            &command,
            Command::Primitive { replace: true, .. } | Command::Polygon { replace: true, .. }
        )
    {
        return Err("Remove graphics before replacing the garment".into());
    }
    let archived_seam_mode = archived_seam_count_mode(&command);
    let mut template = source.clone();
    let mut selected = None;
    let mut new_point = None;
    match command {
        Command::ConstructPoint {
            target,
            reference,
            operation,
        } => {
            let position = constructed_point(source, &target, &reference, operation)?;
            let (index, anchor, _) = construction_corner(source, &target)?;
            // Freeze fallback layouts before changing any width, so unrelated
            // pieces do not shift and the reference remains where it was chosen.
            for (i, panel) in template.panels.iter_mut().enumerate() {
                panel.layout_2d = Some(layout(source, i));
            }
            remap_anchors(&mut template.panels[index], &[anchor], |_| position)?;
            normalize(&mut template.panels[index]);
            selected = Some(target.panel);
        }
        Command::Freehand {
            samples,
            tolerance_m,
            meshing,
            fabric,
        } => {
            let mut polygon = freehand_contour(&samples, tolerance_m, meshing)?;
            let lo = polygon
                .points
                .iter()
                .chain(polygon.curves.values().flatten())
                .copied()
                .fold(DVec2::splat(f64::INFINITY), DVec2::min);
            polygon.translate_material(-lo);
            let id = unused_panel_id(&template);
            let translation = if let Some(first) = template.panels.first() {
                let delta = lo - layout(&template, 0);
                first.placement.translation + DVec3::new(delta.x, -delta.y, 0.12)
            } else {
                DVec3::new(0., 1.5, 0.45)
            };
            let mut panel = Panel {
                id: id.clone(),
                name: id.clone(),
                pattern: Pattern {
                    width: 1.,
                    height: 1.,
                    nx: 1,
                    ny: 1,
                },
                polygon: Some(polygon),
                fabric,
                grain_degrees: 90.,
                placement: Placement {
                    translation,
                    ..Default::default()
                },
                pins: vec![],
                pin_points: vec![],
                cutting: Default::default(),
                layout_2d: Some(lo),
                layout_rotation_degrees: 0.,
            };
            normalize(&mut panel);
            template.panels.push(panel);
            template.version = 2;
            selected = Some(id);
        }
        Command::LinkedMirror { panel, axis } => {
            let copy = geometry::mirror(&mut template, &panel, axis, Some(1))?;
            template
                .mirror_links
                .push(crate::garment::template::MirrorLink {
                    a: panel,
                    b: copy.clone(),
                    axis,
                });
            selected = Some(copy);
        }
        Command::UnlinkMirror { panel } => {
            template
                .mirror_links
                .retain(|l| l.a != panel && l.b != panel);
            selected = Some(panel);
        }
        Command::Paste { clipboard, center } => {
            selected = clipboard.paste(&mut template, center)?.first().cloned();
        }
        Command::LayoutGroup { panels, delta } => {
            if !delta.is_finite() || panels.is_empty() {
                return Err("Select panels and a finite layout offset".into());
            }
            let ids: std::collections::BTreeSet<_> = panels.iter().collect();
            if ids
                .iter()
                .any(|id| !template.panels.iter().any(|p| &p.id == *id))
            {
                return Err("Panel not found".into());
            }
            // Resolve implicit layouts before mutating any panel.
            let origins: Vec<_> = (0..template.panels.len())
                .map(|i| layout(&template, i))
                .collect();
            for (p, origin) in template.panels.iter_mut().zip(origins) {
                if ids.contains(&p.id) {
                    p.layout_2d = Some(origin + delta);
                }
            }
        }
        Command::Primitive {
            kind,
            size,
            sweep_degrees,
            origin,
            meshing,
            fabric,
            replace,
        } => {
            let polygon = crate::garment::shapes::primitive(kind, size, sweep_degrees, meshing)?;
            selected = Some(geometry::add_polygon(
                &mut template,
                polygon,
                origin,
                fabric,
                replace,
            )?);
        }
        Command::Mirror {
            panel,
            axis,
            copy_side,
        } => selected = Some(geometry::mirror(&mut template, &panel, axis, copy_side)?),
        Command::Boolean {
            a,
            b,
            op,
            keep_tool,
        } => selected = Some(geometry::boolean(&mut template, &a, &b, op, keep_tool)?),
        Command::InternalLine {
            panel,
            points,
            tangents,
        } => {
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let poly = p
                .polygon
                .as_mut()
                .ok_or("Internal lines require a v2 polygonal panel")?;
            let id = unused_id("line", poly.paths()?.into_iter().map(|(name, _)| name));
            poly.lines.push(crate::garment::domain::InternalLine {
                id,
                points,
                tangents,
                closed: false,
                group: None,
            });
            selected = Some(panel);
        }
        Command::InternalPolygon {
            panel,
            points,
            tangents,
        } => {
            if points.len() < 3 {
                return Err("An internal shape needs at least 3 points".into());
            }
            let tangents = if tangents.is_empty() {
                vec![DVec2::ZERO; points.len()]
            } else if tangents.len() != points.len() {
                return Err("Internal shape tangents must match its points".into());
            } else {
                tangents
            };
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let poly = p
                .polygon
                .as_mut()
                .ok_or("Internal shapes require a drafted panel")?;
            let id = unused_id("shape", poly.paths()?.into_iter().map(|(name, _)| name));
            poly.lines.push(crate::garment::domain::InternalLine {
                id,
                points,
                tangents,
                closed: true,
                group: None,
            });
            selected = Some(panel);
        }
        Command::RemoveLine { panel, line } => {
            if seam_uses(&template, &panel, &line) {
                return Err("Remove the seam before deleting its internal line".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let poly = p
                .polygon
                .as_mut()
                .ok_or("A v2 polygonal panel is required")?;
            if !poly.lines.iter().any(|l| l.id == line) {
                return Err("Internal line not found".into());
            }
            poly.lines.retain(|l| l.id != line);
            prune_archived_boundaries(&mut template, &panel, &[line]);
            selected = Some(panel);
        }
        Command::Ruffle {
            panel,
            line,
            width,
            ratio,
        } => {
            selected = Some(geometry::ruffle(
                &mut template,
                &panel,
                &line,
                width,
                ratio,
            )?)
        }
        Command::InternalShape {
            panel,
            kind,
            center,
            size,
            count,
            interval_m,
            angle_degrees,
        } => {
            if !(1..=50).contains(&count) {
                return Err("Create between 1 and 50 shapes at a time".into());
            }
            if !interval_m.is_finite() || !angle_degrees.is_finite() {
                return Err("The interval and angle must be finite".into());
            }
            let index = panel_index(&template, &panel)?;
            let poly = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Internal shapes require a drafted panel")?;
            for at in crate::garment::shapes2d::replicate(center, count, interval_m, angle_degrees)
            {
                let id = unused_id("shape", poly.paths()?.into_iter().map(|(name, _)| name));
                poly.lines.push(crate::garment::shapes2d::internal_shape(
                    id, kind, at, size,
                )?);
            }
            selected = Some(panel);
        }
        Command::ConvertToHole { panel, line } => {
            if seam_uses(&template, &panel, &line) {
                return Err("Remove the seam on this shape before cutting it out".into());
            }
            let index = panel_index(&template, &panel)?;
            let poly = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Holes require a drafted panel")?;
            let at = poly
                .lines
                .iter()
                .position(|l| l.id == line)
                .ok_or("Internal shape not found")?;
            let hole = crate::garment::shapes2d::shape_to_hole(&poly.lines[at])?;
            poly.lines.remove(at);
            poly.holes.push(hole);
            prune_archived_boundaries(&mut template, &panel, &[line]);
            selected = Some(panel);
        }
        Command::ConvertToInternalShape { panel, hole } => {
            let index = panel_index(&template, &panel)?;
            let edges = template.panels[index]
                .polygon
                .as_ref()
                .and_then(|poly| poly.holes.get(hole))
                .ok_or("Hole not found")?
                .edges
                .clone();
            if edges.iter().any(|e| seam_uses(&template, &panel, e)) {
                return Err("Remove the seams on this hole before filling it".into());
            }
            let poly = template.panels[index].polygon.as_mut().unwrap();
            let rim = poly.holes.remove(hole);
            let id = unused_id("shape", poly.paths()?.into_iter().map(|(name, _)| name));
            poly.lines
                .push(crate::garment::shapes2d::hole_to_shape(id, &rim)?);
            prune_archived_boundaries(&mut template, &panel, &edges);
            selected = Some(panel);
        }
        Command::Spiral {
            spiral,
            origin,
            meshing,
            fabric,
        } => {
            let polygon = spiral.polygon(meshing)?;
            selected = Some(geometry::add_polygon(
                &mut template,
                polygon,
                origin,
                fabric,
                false,
            )?);
        }
        Command::TransformPointGroups {
            groups,
            pivot,
            rotation_degrees,
            scale,
        } => {
            if !pivot.is_finite() || !rotation_degrees.is_finite() || groups.is_empty() {
                return Err("Select points and a finite rotation".into());
            }
            arrange2d::validate_scale(scale)?;
            freeze_layouts(&mut template);
            let mut seen = std::collections::BTreeSet::new();
            for (id, points) in groups {
                if !seen.insert(id.clone()) {
                    return Err("A panel may occur only once in a point transform".into());
                }
                let index = panel_index(&template, &id)?;
                let (origin, degrees) = (
                    layout(&template, index),
                    template.panels[index].layout_rotation_degrees,
                );
                let map = |uv: DVec2| {
                    let board = origin + rotate_2d(uv, degrees);
                    rotate_2d(
                        arrange2d::affine(board, pivot, rotation_degrees, scale) - origin,
                        -degrees,
                    )
                };
                let panel = &mut template.panels[index];
                let attachments = if let Some(polygon) = panel.polygon.as_ref() {
                    let count = polygon.points.len();
                    let mut changed_edges = std::collections::BTreeSet::new();
                    for &pt in &points {
                        if pt < count {
                            changed_edges.insert(polygon.edges[pt].clone());
                            changed_edges.insert(polygon.edges[(pt + count - 1) % count].clone());
                        }
                    }
                    shapes::capture_edge_attachments(polygon, |e| changed_edges.contains(e), true)?
                } else {
                    Vec::new()
                };
                arrange2d::transform_anchors(panel, &points, map)?;
                normalize(panel);
                if let Some(polygon) = panel.polygon.as_mut() {
                    reattach_edited_edges(polygon, &attachments, |_, _| false)?;
                }
            }
        }
        Command::AlignPointGroups {
            groups,
            mode,
            reference,
        } => {
            if groups.is_empty() {
                return Err("Select points to align".into());
            }
            freeze_layouts(&mut template);
            let reference = match reference {
                Some((id, k)) => {
                    let index = panel_index(&template, &id)?;
                    let uv = *template.panels[index]
                        .polygon
                        .as_ref()
                        .and_then(|poly| poly.points.get(k))
                        .ok_or("Reference point not found")?;
                    Some(arrange2d::board_point(&template, index, uv))
                }
                None => None,
            };
            let mut flat = Vec::new();
            for (id, points) in &groups {
                let index = panel_index(&template, id)?;
                let poly = template.panels[index]
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                for &k in points {
                    let uv = *poly.points.get(k).ok_or("Point index out of range")?;
                    flat.push((index, k, arrange2d::board_point(&template, index, uv)));
                }
            }
            if flat.len() < 2 && reference.is_none() {
                return Err("Select at least two points to align".into());
            }
            let positions: Vec<DVec2> = flat.iter().map(|(_, _, b)| *b).collect();
            let targets = arrange2d::align_points(&positions, mode, reference)?;
            // Material deltas first: every board position is read before any panel moves.
            let moves: Vec<(usize, usize, DVec2)> = flat
                .iter()
                .zip(&targets)
                .map(|((index, k, board), target)| {
                    (
                        *index,
                        *k,
                        arrange2d::material_point(&template, *index, *target)
                            - arrange2d::material_point(&template, *index, *board),
                    )
                })
                .collect();
            let mut touched = std::collections::BTreeSet::new();
            for (index, k, delta) in moves {
                remap_anchors(&mut template.panels[index], &[k], |uv| uv + delta)?;
                touched.insert(index);
            }
            for index in touched {
                normalize(&mut template.panels[index]);
            }
        }
        Command::ScalePanel { panel, scale } => {
            arrange2d::validate_scale(scale)?;
            freeze_layouts(&mut template);
            let index = panel_index(&template, &panel)?;
            let p = &mut template.panels[index];
            let pivot = DVec2::new(p.pattern.width, p.pattern.height) * 0.5;
            // `normalize` moves the board origin by the new bounds' corner, so the piece stays
            // centred where it was; touching ends on curved edges re-attach after re-flattening.
            scale_panel_and_normalize(p, pivot, scale)?;
            selected = Some(panel);
        }
        Command::RunScript { template: new } => {
            let mut new = *new;
            for p in &mut new.panels {
                let old_panel = source.panels.iter().find(|old| old.id == p.id);
                let changed = old_panel.is_none_or(|old| {
                    serde_json::to_value(&old.polygon).ok() != serde_json::to_value(&p.polygon).ok()
                });
                if changed && p.polygon.is_some() {
                    // If the script modified an existing panel's outline without moving a line
                    // endpoint that previously touched that outline, re-attach it through the
                    // shared helper (or refuse naming the line).
                    let script_att: Vec<shapes::EdgeTouchAttachment> = if let (
                        Some(old_poly),
                        Some(new_poly),
                    ) = (
                        old_panel.and_then(|op| op.polygon.as_ref()),
                        p.polygon.as_ref(),
                    ) {
                        if old_poly.points != new_poly.points || old_poly.curves != new_poly.curves
                        {
                            let old_atts =
                                shapes::capture_edge_attachments(old_poly, |_| true, true)?;
                            let new_outer = new_poly.outer_points().ok();
                            let mut closed_new = new_outer.clone().unwrap_or_default();
                            if let Some(&first) = closed_new.first() {
                                closed_new.push(first);
                            }
                            let mut to_fix = Vec::new();
                            for att in old_atts {
                                let Some(old_line) =
                                    old_poly.lines.iter().find(|l| l.id == att.line_id)
                                else {
                                    continue;
                                };
                                let Some(new_line) =
                                    new_poly.lines.iter().find(|l| l.id == att.line_id)
                                else {
                                    continue;
                                };
                                if let (Some(&old_q), Some(&new_q)) = (
                                    old_line.points.get(att.point_idx),
                                    new_line.points.get(att.point_idx),
                                ) && old_q.distance(new_q) <= 1e-12
                                {
                                    let dist = if closed_new.len() >= 2 {
                                        shapes::project_onto_polyline(&closed_new, new_q).0
                                    } else {
                                        f64::INFINITY
                                    };
                                    if dist > shapes::CURVE_TOUCH_TOL_M {
                                        if new_poly.edges.iter().any(|e| e == &att.edge) {
                                            to_fix.push(att);
                                        } else {
                                            return Err(format!(
                                                "Script edit detached internal line '{}' from removed boundary '{}'",
                                                att.line_id, att.edge
                                            ));
                                        }
                                    }
                                }
                            }
                            to_fix
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };
                    normalize(p);
                    if let Some(poly) = p.polygon.as_mut() {
                        reattach_edited_edges(poly, &script_att, |_, _| false)?;
                    }
                }
            }
            template = new;
            selected = template.panels.first().map(|p| p.id.clone());
        }
        Command::FitPieces { scales } => {
            if scales.is_empty() {
                return Err("No piece needs resizing".into());
            }
            freeze_layouts(&mut template);
            for (panel, scale) in &scales {
                arrange2d::validate_scale(*scale)?;
                let index = panel_index(&template, panel)?;
                let p = &mut template.panels[index];
                let pivot = DVec2::new(p.pattern.width, p.pattern.height) * 0.5;
                scale_panel_and_normalize(p, pivot, *scale)?;
            }
            for seam in &mut template.seams {
                if seam
                    .references()
                    .any(|r| scales.iter().any(|(p, _)| *p == r.panel))
                {
                    seam.allow_ease = true;
                }
            }
            selected = scales.first().map(|(p, _)| p.clone());
        }
        Command::AlignPanels {
            panels,
            reference,
            mode,
        } => {
            let reference_index = panel_index(&template, &reference)?;
            let indices: Vec<usize> = panels
                .iter()
                .map(|id| panel_index(&template, id))
                .collect::<Result<_, _>>()?;
            if indices.is_empty() {
                return Err("Select the pieces to align".into());
            }
            freeze_layouts(&mut template);
            let boxes: Vec<_> = indices
                .iter()
                .map(|i| arrange2d::board_bounds(&template, *i))
                .collect::<Result<_, _>>()?;
            let reference_box = arrange2d::board_bounds(&template, reference_index)?;
            let offsets = arrange2d::align_box_offsets(&boxes, reference_box, mode)?;
            for (index, offset) in indices.into_iter().zip(offsets) {
                let origin = layout(&template, index);
                template.panels[index].layout_2d = Some(origin + offset);
            }
            selected = Some(reference);
        }
        Command::DistributePanels {
            panels,
            axis,
            gap_m,
        } => {
            if !gap_m.is_finite() || !(-10.0..=10.0).contains(&gap_m) {
                return Err("The spacing must be finite and within ±10 m".into());
            }
            let indices: Vec<usize> = panels
                .iter()
                .map(|id| panel_index(&template, id))
                .collect::<Result<_, _>>()?;
            if indices.len() < 2 {
                return Err("Select at least two pieces to distribute".into());
            }
            freeze_layouts(&mut template);
            let boxes: Vec<_> = indices
                .iter()
                .map(|i| arrange2d::board_bounds(&template, *i))
                .collect::<Result<_, _>>()?;
            for (index, offset) in indices
                .into_iter()
                .zip(arrange2d::distribute_offsets(&boxes, axis, gap_m))
            {
                let origin = layout(&template, index);
                template.panels[index].layout_2d = Some(origin + offset);
            }
        }
        Command::SetLength {
            panel,
            edge,
            length_m,
            moving,
        } => {
            if !length_m.is_finite() || !(0.001..=50.).contains(&length_m) {
                return Err("The length must be between 1 mm and 50 m".into());
            }
            let index = panel_index(&template, &panel)?;
            let p = &mut template.panels[index];
            let polygon = p
                .polygon
                .as_ref()
                .ok_or("This panel has no editable contour")?;
            let k = polygon
                .edges
                .iter()
                .position(|name| name == &edge)
                .ok_or("Boundary not found")?;
            let n = polygon.points.len();
            let next = (k + 1) % n;
            let prev = (k + n - 1) % n;
            let affected_edges: std::collections::BTreeSet<String> = [prev, k, next]
                .into_iter()
                .map(|ei| polygon.edges[ei].clone())
                .collect();
            let set_len_att =
                shapes::capture_edge_attachments(polygon, |e| affected_edges.contains(e), true)?;
            for _ in 0..4 {
                let polygon = p
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                let current = edge_length(polygon, &edge)?;
                if current <= 0. {
                    return Err("Boundary has zero length".into());
                }
                if (current - length_m).abs() <= length_m * 1e-12 {
                    break;
                }
                let factor = length_m / current;
                let pivot = arrange2d::scale_pivot(polygon.points[k], polygon.points[next], moving);
                let own = polygon.curves.get(&edge).copied();
                let scale = move |q: DVec2| pivot + (q - pivot) * factor;
                remap_anchors_raw(p, &[k, next], scale)?;
                // The boundary's own handles scale with it, so its curve keeps its shape.
                if let Some([first, second]) = own
                    && let Some(poly_mut) = p.polygon.as_mut()
                {
                    poly_mut
                        .curves
                        .insert(edge.clone(), [scale(first), scale(second)]);
                }
            }
            if let Some(polygon) = p.polygon.as_mut()
                && polygon.target_lengths.contains_key(&edge)
            {
                polygon.target_lengths.insert(edge.clone(), length_m);
            }
            normalize(p);
            if let Some(polygon) = p.polygon.as_mut() {
                reattach_edited_edges(polygon, &set_len_att, |_, _| false)?;
            }
            selected = Some(panel);
        }
        Command::MatchUp {
            reference,
            moved,
            anchor,
        } => {
            let r = panel_index(&template, &reference.0)?;
            let m = panel_index(&template, &moved.0)?;
            if r == m {
                return Err("Pick a boundary on another piece".into());
            }
            freeze_layouts(&mut template);
            let ends = |t: &GarmentTemplate, i: usize, edge: &str| -> Result<[DVec2; 2], String> {
                let polygon = t.panels[i]
                    .polygon
                    .as_ref()
                    .ok_or("Matching up needs drafted pieces")?;
                let k = polygon
                    .edges
                    .iter()
                    .position(|name| name == edge)
                    .ok_or("Boundary not found")?;
                let next = (k + 1) % polygon.points.len();
                Ok([
                    arrange2d::board_point(t, i, polygon.points[k]),
                    arrange2d::board_point(t, i, polygon.points[next]),
                ])
            };
            let a = ends(&template, r, &reference.1)?;
            let b = ends(&template, m, &moved.1)?;
            let origin = layout(&template, m);
            let (degrees, shift) = arrange2d::match_up(a, b, origin, anchor)?;
            let panel = &mut template.panels[m];
            panel.layout_rotation_degrees =
                (panel.layout_rotation_degrees + degrees + 180.).rem_euclid(360.) - 180.;
            panel.layout_2d = Some(origin + shift);
            selected = Some(moved.0);
        }
        Command::CloneShapeAsPanel {
            panel,
            line,
            origin,
        } => {
            let index = panel_index(&template, &panel)?;
            let source = &template.panels[index];
            let polygon = source
                .polygon
                .as_ref()
                .ok_or("Internal shapes require a drafted panel")?;
            let shape = polygon
                .lines
                .iter()
                .find(|l| l.id == line)
                .ok_or("Internal shape not found")?;
            let outline =
                crate::garment::shapes2d::shape_outline_polygon(shape, polygon.meshing_settings())?;
            let (fabric, rotation) = (source.fabric.clone(), source.layout_rotation_degrees);
            let id = geometry::add_polygon(&mut template, outline, origin, fabric, false)?;
            // Keep the source piece's board rotation, turning about `origin`.
            let clone = template.panels.last_mut().unwrap();
            let lo = clone.layout_2d.unwrap_or(origin) - origin;
            clone.layout_rotation_degrees = rotation;
            clone.layout_2d = Some(origin + rotate_2d(lo, rotation));
            selected = Some(id);
        }
        Command::ClonePanelAsShape {
            source,
            target,
            center,
        } => {
            if !center.is_finite() {
                return Err("Invalid position".into());
            }
            let s = panel_index(&template, &source)?;
            let t = panel_index(&template, &target)?;
            let outline = template.panels[s]
                .polygon
                .as_ref()
                .ok_or("Only drafted pieces can become internal shapes")?;
            let polygon = template.panels[t]
                .polygon
                .as_ref()
                .ok_or("Internal shapes require a drafted panel")?;
            let id = unused_id("shape", polygon.paths()?.into_iter().map(|(name, _)| name));
            let mut line = crate::garment::shapes2d::outline_to_shape(id, outline)?;
            let samples = line.samples()?;
            let (lo, hi) = arrange2d::bounds(&samples).ok_or("Empty outline")?;
            let shift = center - (lo + hi) * 0.5;
            for point in &mut line.points {
                *point += shift;
            }
            template.panels[t]
                .polygon
                .as_mut()
                .unwrap()
                .lines
                .push(line);
            selected = Some(target);
        }
        Command::OffsetAsLines {
            panel,
            path,
            count,
            distance_m,
            reverse,
            extend,
        } => {
            use crate::garment::lines2d;
            let index = panel_index(&template, &panel)?;
            let polygon = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Internal lines require a drafted panel")?;
            let mut lines = vec![];
            let mut names: Vec<String> = polygon.paths()?.into_iter().map(|(n, _)| n).collect();
            let mut fresh = |prefix: &str| {
                let id = unused_id(prefix, names.clone().into_iter());
                names.push(id.clone());
                id
            };
            match &path {
                Some(name) => {
                    for points in
                        lines2d::offset_lines(polygon, name, count, distance_m, reverse, extend)?
                    {
                        lines.push(lines2d::line_from_polyline_inside(
                            polygon,
                            fresh("offset"),
                            &points,
                        )?);
                    }
                }
                None => {
                    for ring in lines2d::offset_outline(polygon, count, distance_m)? {
                        lines.push(lines2d::shape_from_ring(fresh("offset"), &ring)?);
                    }
                }
            }
            polygon.lines.extend(lines);
            selected = Some(panel);
        }
        Command::PerpendicularLine {
            panel,
            path,
            at_m,
            angle_degrees,
            length_m,
            reverse,
        } => {
            let index = panel_index(&template, &panel)?;
            let polygon = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Internal lines require a drafted panel")?;
            let [a, b] = crate::garment::lines2d::perpendicular_line(
                polygon,
                &path,
                at_m,
                angle_degrees,
                length_m,
                reverse,
            )?;
            let id = unused_id("line", polygon.paths()?.into_iter().map(|(n, _)| n));
            polygon.lines.push(crate::garment::domain::InternalLine {
                id,
                points: vec![a, b],
                tangents: vec![DVec2::ZERO; 2],
                closed: false,
                group: None,
            });
            selected = Some(panel);
        }
        Command::AddPleats {
            panel,
            edge,
            count,
            depth_m,
            kind,
            tack,
        } => {
            use crate::garment::{lines2d, pleats, template::TackPoint};
            /// How far inside the segment a pleat's tack holds the fabric, metres.
            const TACK_INSET_M: f64 = 0.003;
            let index = panel_index(&template, &panel)?;
            let polygon = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Pleats require a drafted panel")?;
            if !polygon.edges.contains(&edge) {
                return Err(format!("Panel {panel} has no segment {edge}"));
            }
            let path = lines2d::path(polygon, &edge)?;
            let length: f64 = path.points.windows(2).map(|w| w[0].distance(w[1])).sum();
            let (creases, tacks) = pleats::layout(length, count, depth_m, kind)?;
            let mut names: Vec<String> = polygon.paths()?.into_iter().map(|(n, _)| n).collect();
            let group = unused_id(
                "pleats",
                polygon.lines.iter().filter_map(|l| l.group.clone()),
            );
            let mut folds = vec![];
            for crease in &creases {
                let [a, b] =
                    lines2d::perpendicular_line(polygon, &edge, crease.at_m, 90., None, false)?;
                let id = unused_id("pleat", names.iter().cloned());
                names.push(id.clone());
                polygon.lines.push(crate::garment::domain::InternalLine {
                    id: id.clone(),
                    points: vec![a, b],
                    tangents: vec![DVec2::ZERO; 2],
                    closed: false,
                    group: Some(group.clone()),
                });
                folds.push(crate::garment::template::LineFold {
                    panel: panel.clone(),
                    line: id,
                    angle: crease.angle,
                    strength: pleats::PLEAT_FOLD_STRENGTH,
                });
            }
            template.line_folds.extend(folds);
            if tack {
                let point = |at: f64| {
                    let (p, tangent) = lines2d::point_at(&path.points, at);
                    TackPoint {
                        panel: panel.clone(),
                        uv: p + tangent.normalize().perp() * path.inward * TACK_INSET_M,
                    }
                };
                for [s, t] in tacks {
                    let id = unused_id("pleat_tack", template.tacks.iter().map(|t| t.id.clone()));
                    template.tacks.push(crate::garment::template::Tack {
                        id,
                        a: point(s),
                        b: point(t),
                    });
                }
            }
            selected = Some(panel);
        }
        Command::TackPleats { panel, group } => {
            use crate::garment::template::{Tack, TackPoint};
            /// How far inside the segment a pleat's tack holds the fabric, metres.
            const TACK_INSET_M: f64 = 0.003;
            let index = panel_index(&template, &panel)?;
            let polygon = template.panels[index]
                .polygon
                .as_ref()
                .ok_or("Pleats require a drafted panel")?;
            let not_pleats = || "Select a line of a set of pleats".to_string();
            // Each crease: where it starts (by its segment), which way it runs, its fold angle.
            let mut creases: Vec<(DVec2, DVec2, f64)> = vec![];
            for line in polygon
                .lines
                .iter()
                .filter(|l| l.group.as_ref() == Some(&group))
            {
                let [start, end] = match line.points.as_slice() {
                    [a, b] => [*a, *b],
                    _ => return Err(not_pleats()),
                };
                let angle = template
                    .line_folds
                    .iter()
                    .find(|f| f.panel == panel && f.line == line.id)
                    .ok_or_else(not_pleats)?
                    .angle;
                creases.push((start, (end - start).normalize_or_zero(), angle));
            }
            if creases.len() < 2 {
                return Err(not_pleats());
            }
            // In the order Pleats laid them: along the segment from its start.
            let outline = polygon.outer_points()?;
            let outline_edges: Vec<[DVec2; 2]> = (0..outline.len())
                .map(|k| [outline[k], outline[(k + 1) % outline.len()]])
                .collect();
            let (lo, hi) = outline.iter().fold(
                (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                |(lo, hi), p| (lo.min(*p), hi.max(*p)),
            );
            let reach = (hi - lo).length() * 2. + 1.;
            let dist_to_outline = |p: DVec2| {
                outline_edges
                    .iter()
                    .map(|[a, b]| {
                        let ab = *b - *a;
                        let len2 = ab.length_squared();
                        if len2 < 1e-24 {
                            p.distance(*a)
                        } else {
                            let t = ((p - *a).dot(ab) / len2).clamp(0.0, 1.0);
                            p.distance(*a + ab * t)
                        }
                    })
                    .fold(f64::INFINITY, f64::min)
            };
            let on_material = |p: DVec2| {
                crate::garment::domain::inside(p, &outline)
                    && !polygon
                        .holes
                        .iter()
                        .any(|h| crate::garment::domain::inside(p, &h.points))
            };
            let eps_snap = crate::garment::planar_arrangement::EPS_SNAP_M;
            let inside = |(p, inward, _): (DVec2, DVec2, f64)| -> DVec2 {
                let d_euclid = dist_to_outline(p);
                let d_outline = if d_euclid <= eps_snap {
                    0.0
                } else {
                    let dir = -inward;
                    let far = p + dir * reach;
                    let mut best: Option<f64> = None;
                    for [c, d] in &outline_edges {
                        let r = far - p;
                        let s = *d - *c;
                        let scale = r.length() * s.length();
                        let denom = r.perp_dot(s);
                        if scale < 1e-24 || denom.abs() <= 1e-12 * scale {
                            continue;
                        }
                        let t = (*c - p).perp_dot(s) / denom;
                        let u = (*c - p).perp_dot(r) / denom;
                        if (-1e-12..=1.0 + 1e-12).contains(&t)
                            && (-1e-12..=1.0 + 1e-12).contains(&u)
                        {
                            let dist = t.clamp(0.0, 1.0) * reach;
                            if on_material(p + dir * (dist * 0.5)) {
                                best = Some(best.map_or(dist, |m| m.min(dist)));
                            }
                        }
                    }
                    best.unwrap_or(d_euclid).clamp(0.0, TACK_INSET_M)
                };
                p + inward * (TACK_INSET_M - d_outline)
            };
            let edge_paths: Vec<crate::garment::lines2d::Path> = polygon
                .edges
                .iter()
                .filter_map(|e| crate::garment::lines2d::path(polygon, e).ok())
                .collect();
            let project_on_path = |pts: &[DVec2], q: DVec2| -> (f64, f64, f64) {
                let mut along = 0.0;
                let mut best = (f64::INFINITY, 0.0);
                for w in pts.windows(2) {
                    let d = w[1] - w[0];
                    let len = d.length();
                    if len < 1e-15 {
                        continue;
                    }
                    let t = ((q - w[0]).dot(d) / (len * len)).clamp(0.0, 1.0);
                    let dist = (w[0] + d * t).distance(q);
                    if dist < best.0 {
                        best = (dist, along + t * len);
                    }
                    along += len;
                }
                (best.0, best.1, along)
            };
            let mut pairs: Vec<[DVec2; 2]> = vec![];
            let mut i = 0;
            while i < creases.len() {
                let a = |k: usize| creases.get(k).map(|c| c.2);
                if a(i + 3).is_some()
                    && a(i) == a(i + 3)
                    && a(i + 1) == a(i + 2)
                    && a(i) != a(i + 1)
                {
                    pairs.push([inside(creases[i]), inside(creases[i + 3])]);
                    i += 4;
                } else if a(i + 1).is_some_and(|b| Some(b) != a(i)) {
                    let (start, next) = (creases[i].0, creases[i + 1].0);
                    let landing_uv = edge_paths
                        .iter()
                        .filter_map(|ep| {
                            let (d0, s0, total) = project_on_path(&ep.points, start);
                            let (d1, s1, _) = project_on_path(&ep.points, next);
                            if d0 <= eps_snap && d1 <= eps_snap {
                                let s_land = s1 + (s1 - s0);
                                if (0.0..=total).contains(&s_land) {
                                    let (p_land, tangent) =
                                        crate::garment::lines2d::point_at(&ep.points, s_land);
                                    let uv = p_land
                                        + tangent.normalize_or_zero().perp()
                                            * ep.inward
                                            * TACK_INSET_M;
                                    return Some((d0.max(d1), uv));
                                }
                            }
                            None
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, uv)| uv)
                        .unwrap_or_else(|| {
                            let landing = start + (next - start) * 2.;
                            inside((landing, creases[i].1, 0.))
                        });
                    pairs.push([inside(creases[i]), landing_uv]);
                    i += 2;
                } else {
                    return Err("Cannot read these lines as knife or box pleats".into());
                }
            }
            let tacked = |p: DVec2, q: DVec2| {
                template.tacks.iter().any(|t| {
                    t.a.panel == panel
                        && t.b.panel == panel
                        && ((t.a.uv.distance(p) < 1e-3 && t.b.uv.distance(q) < 1e-3)
                            || (t.a.uv.distance(q) < 1e-3 && t.b.uv.distance(p) < 1e-3))
                })
            };
            let fresh: Vec<[DVec2; 2]> =
                pairs.into_iter().filter(|[p, q]| !tacked(*p, *q)).collect();
            if fresh.is_empty() {
                return Err("Those pleats are tacked already".into());
            }
            for [p, q] in fresh {
                let id = unused_id("pleat_tack", template.tacks.iter().map(|t| t.id.clone()));
                template.tacks.push(Tack {
                    id,
                    a: TackPoint {
                        panel: panel.clone(),
                        uv: p,
                    },
                    b: TackPoint {
                        panel: panel.clone(),
                        uv: q,
                    },
                });
            }
            selected = Some(panel);
        }
        Command::CleanUpPoints {
            panels,
            overlap_m,
            straight_degrees,
        } => {
            use crate::garment::lines2d;
            if !overlap_m.is_finite() || !(0.0..=0.01).contains(&overlap_m) {
                return Err("The overlap distance must be between 0 and 10 mm".into());
            }
            if straight_degrees.is_some_and(|d| !(0.0..=10.0).contains(&d)) {
                return Err("The straightness limit must be between 0° and 10°".into());
            }
            let mut changed = 0;
            for id in &panels {
                let index = panel_index(&template, id)?;
                let sewn: Vec<String> = template.panels[index]
                    .polygon
                    .as_ref()
                    .map(|p| {
                        p.edges
                            .iter()
                            .filter(|e| seam_uses(&template, id, e))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let p = &mut template.panels[index];
                let Some(polygon) = p.polygon.as_mut() else {
                    continue;
                };
                let keep = |e: &str| {
                    sewn.iter().any(|s| s == e)
                        || polygon.target_lengths.contains_key(e)
                        || polygon.seam_allowances.contains_key(e)
                        || polygon.notches.contains_key(e)
                        || polygon.corner_treatments.contains_key(e)
                };
                let points = lines2d::removable_points(polygon, overlap_m, straight_degrees, keep);
                let mut changed_edges = Vec::new();
                let cleanup_touches = if !points.is_empty() && !polygon.lines.is_empty() {
                    let n = polygon.points.len();
                    let mut removed_set = std::collections::BTreeSet::new();
                    let mut affected_edges = std::collections::BTreeSet::new();
                    for &k in &points {
                        removed_set.insert(k);
                        affected_edges.insert(polygon.edges[k].clone());
                        affected_edges.insert(polygon.edges[(k + n - 1) % n].clone());
                    }
                    let surviving_corners: Vec<DVec2> = (0..n)
                        .filter(|i| !removed_set.contains(i))
                        .map(|i| polygon.points[i])
                        .collect();
                    shapes::capture_outline_touches(polygon, |e| affected_edges.contains(e), true)?
                        .into_iter()
                        .filter(|t| {
                            !surviving_corners
                                .iter()
                                .any(|c| t.old_pos.distance(*c) <= 1e-12)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                for k in &points {
                    let n = polygon.edges.len();
                    let prev = (*k + n - 1) % n;
                    changed_edges.push(polygon.edges[prev].clone());
                    polygon.points.remove(*k);
                    let edge = polygon.edges.remove(*k);
                    changed_edges.push(edge.clone());
                    polygon.curves.remove(&edge);
                }
                changed += points.len();
                for line in &mut polygon.lines {
                    let removed_line_pts = lines2d::removable_line_points(line, overlap_m);
                    if !removed_line_pts.is_empty() {
                        changed_edges.push(line.id.clone());
                        for k in removed_line_pts {
                            line.points.remove(k);
                            line.tangents.remove(k);
                            changed += 1;
                        }
                    }
                }
                let shift = normalize_with_shift(p);
                if let Some(poly_mut) = p.polygon.as_mut() {
                    reattach_edited_outline_touches(poly_mut, &cleanup_touches, shift, None)?;
                }
                prune_archived_boundaries(&mut template, id, &changed_edges);
            }
            if changed == 0 {
                return Err("No points to remove".into());
            }
            selected = panels.first().cloned();
        }
        Command::GroupLines { panel, lines } => {
            let index = panel_index(&template, &panel)?;
            let polygon = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Internal lines require a drafted panel")?;
            if lines.len() < 2 {
                return Err("Pick at least two internal lines to group".into());
            }
            if let Some(missing) = lines
                .iter()
                .find(|id| !polygon.lines.iter().any(|l| &l.id == *id))
            {
                return Err(format!("Internal line {missing} not found"));
            }
            let joined: Vec<String> = polygon
                .lines
                .iter()
                .filter(|l| lines.contains(&l.id))
                .filter_map(|l| l.group.clone())
                .collect();
            let name = joined.first().cloned().unwrap_or_else(|| {
                unused_id(
                    "group",
                    polygon.lines.iter().filter_map(|l| l.group.clone()),
                )
            });
            for line in &mut polygon.lines {
                if lines.contains(&line.id)
                    || line.group.as_ref().is_some_and(|g| joined.contains(g))
                {
                    line.group = Some(name.clone());
                }
            }
            selected = Some(panel);
        }
        Command::UngroupLines { panel, line } => {
            let index = panel_index(&template, &panel)?;
            let polygon = template.panels[index]
                .polygon
                .as_mut()
                .ok_or("Internal lines require a drafted panel")?;
            let group = polygon
                .lines
                .iter()
                .find(|l| l.id == line)
                .ok_or("Internal line not found")?
                .group
                .clone()
                .ok_or("This line is not in a group")?;
            for l in &mut polygon.lines {
                if l.group.as_ref() == Some(&group) {
                    l.group = None;
                }
            }
            selected = Some(panel);
        }
        Command::OptimizeCurvePoints { panels, ratio } => {
            if !(0.0..=1.0).contains(&ratio) {
                return Err("The ratio must be between 0 and 100 %".into());
            }
            let mut changed = 0;
            for id in &panels {
                let index = panel_index(&template, id)?;
                let kept = protected_boundaries(&template, index);
                let sewn_lines: Vec<String> = template.panels[index]
                    .polygon
                    .as_ref()
                    .map(|p| {
                        p.lines
                            .iter()
                            .filter(|l| seam_uses(&template, id, &l.id))
                            .map(|l| l.id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let p = &mut template.panels[index];
                let Some(polygon) = p.polygon.as_mut() else {
                    continue;
                };
                // Capture internal-line points touching the outline before curve optimization.
                let opt_touches = if !polygon.lines.is_empty() {
                    shapes::capture_outline_touches(polygon, |_| true, true)?
                } else {
                    Vec::new()
                };
                let before = polygon.points.len()
                    + polygon.lines.iter().map(|l| l.points.len()).sum::<usize>();
                let old_edges = polygon.edges.clone();
                let old_points = polygon.points.clone();
                let old_curves = polygon.curves.clone();
                crate::garment::curvefit::optimize_outline(polygon, ratio, |e| {
                    kept.iter().any(|k| k == e)
                })?;
                let mut changed_edges = Vec::new();
                let old_n = old_edges.len();
                let new_n = polygon.edges.len();
                for (i, edge) in old_edges.iter().enumerate() {
                    let kept_unchanged =
                        polygon
                            .edges
                            .iter()
                            .position(|e| e == edge)
                            .is_some_and(|j| {
                                polygon.points[j] == old_points[i]
                                    && polygon.points[(j + 1) % new_n]
                                        == old_points[(i + 1) % old_n]
                                    && polygon.curves.get(edge) == old_curves.get(edge)
                            });
                    if !kept_unchanged {
                        changed_edges.push(edge.clone());
                    }
                }
                for line in &mut polygon.lines {
                    if !sewn_lines.contains(&line.id) {
                        let before_pts = line.points.clone();
                        let before_tans = line.tangents.clone();
                        crate::garment::curvefit::optimize_line(line, ratio)?;
                        if line.points != before_pts || line.tangents != before_tans {
                            changed_edges.push(line.id.clone());
                        }
                    }
                }
                let after = polygon.points.len()
                    + polygon.lines.iter().map(|l| l.points.len()).sum::<usize>();
                changed += before.saturating_sub(after);
                let shift = normalize_with_shift(p);
                if let Some(poly_mut) = p.polygon.as_mut() {
                    reattach_edited_outline_touches(poly_mut, &opt_touches, shift, Some(2e-3))?;
                }
                prune_archived_boundaries(&mut template, id, &changed_edges);
            }
            if changed == 0 {
                return Err("No curve points to optimize".into());
            }
            selected = panels.first().cloned();
        }
        Command::SetBoardLocks {
            panels,
            internal_lines,
        } => {
            if let Some(id) = panels
                .iter()
                .find(|id| !template.panels.iter().any(|p| &p.id == *id))
            {
                return Err(format!("Cannot lock {id}: panel not found"));
            }
            if panels == template.locked_panels && internal_lines == template.internal_lines_locked
            {
                return Err("The 2D locks are already set that way".into());
            }
            template.locked_panels = panels;
            template.internal_lines_locked = internal_lines;
            // A locked piece cannot stay selected on the board.
            selected = None;
        }
        Command::AttachPins { attached } => {
            if template.pin_targets.is_empty() {
                return Err(
                    "There are no pins to attach; pin points with the Pin tool first".into(),
                );
            }
            if template.pins_attached == attached {
                return Err(if attached {
                    "The pins are attached to the avatar already".into()
                } else {
                    "The pins are not attached to the avatar".into()
                });
            }
            template.pins_attached = attached;
        }
        Command::FlipNormals { panels } => {
            if panels.is_empty() {
                return Err("Select pieces to flip".into());
            }
            for id in &panels {
                if !template.panels.iter().any(|p| &p.id == id) {
                    return Err(format!("Cannot flip {id}: panel not found"));
                }
                if !template.flipped_panels.remove(id) {
                    template.flipped_panels.insert(id.clone());
                }
            }
            selected = panels.first().cloned();
        }
        Command::SetSeamFold { seam, fold } => {
            if !template.seams.iter().any(|s| s.id == seam) {
                return Err(format!("There is no seam {seam}"));
            }
            let before = template.seam_folds.get(&seam).cloned();
            if before == fold {
                return Err("The seam is set that way already".into());
            }
            match fold {
                Some(f) => {
                    template.seam_folds.insert(seam, f);
                }
                None => {
                    template.seam_folds.remove(&seam);
                }
            }
        }
        Command::SetSeamZipper { seam, zipper } => {
            if !template.seams.iter().any(|s| s.id == seam) {
                return Err(format!("There is no seam {seam}"));
            }
            if template.seam_zippers.get(&seam) == zipper.as_ref() {
                return Err("The seam is set that way already".into());
            }
            match zipper {
                Some(z) => {
                    template.seam_zippers.insert(seam, z);
                }
                None => {
                    template.seam_zippers.remove(&seam);
                }
            }
        }
        Command::AddTack { tack } => {
            for p in [&tack.a, &tack.b] {
                if !template.panels.iter().any(|q| q.id == p.panel) || !p.uv.is_finite() {
                    return Err(format!("Tack {} refers to an unknown panel", tack.id));
                }
            }
            if template.tacks.iter().any(|t| t.id == tack.id) {
                return Err(format!("A tack called {} exists already", tack.id));
            }
            selected = Some(tack.a.panel.clone());
            template.tacks.push(tack);
        }
        Command::RemoveTacks { ids } => {
            if ids.is_empty() {
                return Err("No tacks to remove".into());
            }
            for id in &ids {
                if !template.tacks.iter().any(|t| &t.id == id) {
                    return Err(format!("There is no tack {id}"));
                }
            }
            template.tacks.retain(|t| !ids.contains(&t.id));
        }
        Command::SetLineFold { panel, line, fold } => {
            if !line_exists(&template, &panel, &line) {
                return Err(format!("Panel {panel} has no internal line {line}"));
            }
            if let Some(f) = &fold
                && (f.panel != panel || f.line != line)
            {
                return Err("The fold belongs to another line".into());
            }
            let before = template
                .line_folds
                .iter()
                .position(|f| f.panel == panel && f.line == line);
            match (before, fold) {
                (None, None) => return Err("That line has no fold".into()),
                (Some(i), None) => {
                    template.line_folds.remove(i);
                }
                (Some(i), Some(f)) => {
                    if template.line_folds[i] == f {
                        return Err("The fold is set that way already".into());
                    }
                    template.line_folds[i] = f;
                }
                (None, Some(f)) => template.line_folds.push(f),
            }
            selected = Some(panel);
        }
        Command::SetLineSpring {
            panel,
            line,
            spring,
        } => {
            if !line_exists(&template, &panel, &line) {
                return Err(format!(
                    "Panel {panel} has no segment or internal line {line}"
                ));
            }
            if let Some(s) = &spring
                && (s.panel != panel || s.line != line)
            {
                return Err("The elastic belongs to another line".into());
            }
            let before = template
                .line_springs
                .iter()
                .position(|s| s.panel == panel && s.line == line);
            match (before, spring) {
                (None, None) => return Err("That line has no elastic or tape".into()),
                (Some(i), None) => {
                    template.line_springs.remove(i);
                }
                (Some(i), Some(s)) => {
                    if template.line_springs[i] == s {
                        return Err("The elastic is set that way already".into());
                    }
                    template.line_springs[i] = s;
                }
                (None, Some(s)) => template.line_springs.push(s),
            }
            selected = Some(panel);
        }
        Command::SetShrink { panels, warp, weft } => {
            if panels.is_empty() {
                return Err("Select pieces to set their shrinkage".into());
            }
            let range = crate::garment::template::SHRINK_RANGE;
            if !range.contains(&warp) || !range.contains(&weft) {
                return Err(format!(
                    "Shrinkage goes from {} to {} %",
                    range.start(),
                    range.end()
                ));
            }
            let mut changed = false;
            for id in &panels {
                if !template.panels.iter().any(|p| &p.id == id) {
                    return Err(format!("Cannot shrink {id}: panel not found"));
                }
                let before = template
                    .panel_shrink
                    .get(id)
                    .copied()
                    .unwrap_or([100., 100.]);
                changed |= before != [warp, weft];
                if warp == 100. && weft == 100. {
                    template.panel_shrink.remove(id);
                } else {
                    template.panel_shrink.insert(id.clone(), [warp, weft]);
                }
            }
            if !changed {
                return Err("The shrinkage is set that way already".into());
            }
            selected = panels.first().cloned();
        }
        Command::SetPressure { panels, pressure } => {
            if panels.is_empty() {
                return Err("Select pieces to set their pressure".into());
            }
            let limit = crate::garment::template::MAX_PRESSURE;
            if !pressure.is_finite() || pressure.abs() > limit {
                return Err(format!("Pressure must be within ±{limit} Pa"));
            }
            let mut changed = false;
            for id in &panels {
                if !template.panels.iter().any(|p| &p.id == id) {
                    return Err(format!("Cannot set the pressure of {id}: panel not found"));
                }
                let before = template.panel_pressure.get(id).copied().unwrap_or(0.);
                changed |= before != pressure;
                if pressure == 0. {
                    template.panel_pressure.remove(id);
                } else {
                    template.panel_pressure.insert(id.clone(), pressure);
                }
            }
            if !changed {
                return Err(format!("The pressure is {pressure} Pa already"));
            }
            selected = panels.first().cloned();
        }
        Command::Strengthen { panels, on } => {
            if panels.is_empty() {
                return Err("Select pieces to strengthen".into());
            }
            let mut changed = false;
            for id in &panels {
                if !template.panels.iter().any(|p| &p.id == id) {
                    return Err(format!("Cannot strengthen {id}: panel not found"));
                }
                changed |= if on {
                    template.strengthened_panels.insert(id.clone())
                } else {
                    template.strengthened_panels.remove(id)
                };
            }
            if !changed {
                return Err(if on {
                    "Those pieces are strengthened already".into()
                } else {
                    "Those pieces are not strengthened".into()
                });
            }
            selected = panels.first().cloned();
        }
        Command::SetLayer { panels, layer } => {
            if panels.is_empty() {
                return Err("Select pieces to put on a layer".into());
            }
            if layer > crate::garment::template::MAX_LAYER {
                return Err(format!(
                    "Layers go from 0 to {}",
                    crate::garment::template::MAX_LAYER
                ));
            }
            let mut changed = false;
            for id in &panels {
                if !template.panels.iter().any(|p| &p.id == id) {
                    return Err(format!("Cannot set the layer of {id}: panel not found"));
                }
                let before = template.panel_layers.get(id).copied().unwrap_or(0);
                changed |= before != layer;
                if layer == 0 {
                    template.panel_layers.remove(id);
                } else {
                    template.panel_layers.insert(id.clone(), layer);
                }
            }
            if !changed {
                return Err(format!("Already on layer {layer}"));
            }
            selected = panels.first().cloned();
        }
        Command::FabricAppearance { fabric, appearance } => {
            if !template.fabrics.iter().any(|f| f.id == fabric) {
                return Err("Fabric not found".into());
            }
            if let Some(appearance) = appearance {
                appearance.validate()?;
                template
                    .fabric_appearance
                    .insert(fabric.clone(), appearance);
            } else {
                template.fabric_appearance.remove(&fabric);
            }
            selected = template
                .panels
                .iter()
                .find(|p| p.fabric == fabric)
                .map(|p| p.id.clone());
        }
        Command::PanelFabricAppearance { panels, appearance } => {
            if panels.is_empty() {
                return Err("Select at least one panel".into());
            }
            if let Some(a) = &appearance {
                a.validate()?;
            }
            let mut target_panels: Vec<String> = Vec::new();
            for id in &panels {
                if !template.panels.iter().any(|p| p.id == *id) {
                    return Err("Panel not found".into());
                }
                if !target_panels.contains(id) {
                    target_panels.push(id.clone());
                }
            }
            let mut distinct_fabrics: Vec<String> = Vec::new();
            for id in &target_panels {
                let fabric_id = template
                    .panels
                    .iter()
                    .find(|p| p.id == *id)
                    .unwrap()
                    .fabric
                    .clone();
                if !distinct_fabrics.contains(&fabric_id) {
                    distinct_fabrics.push(fabric_id);
                }
            }
            for old_id in distinct_fabrics {
                let original = template
                    .fabrics
                    .iter()
                    .find(|f| f.id == old_id)
                    .cloned()
                    .ok_or("Fabric not found")?;
                let all_users_selected = template
                    .panels
                    .iter()
                    .filter(|p| p.fabric == old_id)
                    .all(|p| target_panels.contains(&p.id));
                let target_fabric_id = if all_users_selected {
                    old_id
                } else {
                    let first_panel_name = target_panels
                        .iter()
                        .find_map(|id| {
                            template
                                .panels
                                .iter()
                                .find(|p| p.id == *id && p.fabric == old_id)
                        })
                        .map(|p| {
                            if p.name.is_empty() {
                                p.id.as_str()
                            } else {
                                p.name.as_str()
                            }
                        })
                        .unwrap_or("Piece")
                        .to_owned();
                    let new_id = unused_id("fabric", template.fabrics.iter().map(|f| f.id.clone()));
                    template.fabrics.push(Fabric {
                        id: new_id.clone(),
                        name: format!("{} ({})", original.name, first_panel_name),
                        properties: original.properties,
                        provenance: original.provenance,
                    });
                    for p in &mut template.panels {
                        if p.fabric == old_id && target_panels.contains(&p.id) {
                            p.fabric = new_id.clone();
                        }
                    }
                    new_id
                };
                if let Some(a) = appearance.clone() {
                    template.fabric_appearance.insert(target_fabric_id, a);
                } else {
                    template.fabric_appearance.remove(&target_fabric_id);
                }
            }
            selected = target_panels.first().cloned();
        }
        Command::RenamePanel { panel, name } => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("Piece name cannot be empty".into());
            }
            if trimmed.chars().count() > 80 {
                return Err("Piece name must be 80 characters or fewer".into());
            }
            if trimmed.chars().any(|c| c.is_control()) {
                return Err("Piece name contains control characters".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            if p.name == trimmed {
                return Err("Piece already has this name".into());
            }
            p.name = trimmed.to_owned();
            selected = Some(panel);
        }
        Command::Fabric {
            panel,
            name,
            properties,
            all_panels,
            provenance,
        } => {
            properties.bind(0.).validate()?;
            if name.trim().is_empty() {
                return Err("Fabric name is empty".into());
            }
            let index = template
                .panels
                .iter()
                .position(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let old_id = template.panels[index].fabric.clone();
            let shared = template
                .panels
                .iter()
                .filter(|p| p.fabric == old_id)
                .count()
                > 1;
            let before = template.fabrics.iter().find(|f| f.id == old_id);
            // A source given with the command wins. Otherwise the fabric keeps its own (`edited`
            // is derived on save), and values typed into a fabric of unknown source become
            // `custom`. A rename alone infers nothing.
            let provenance = provenance.or_else(|| {
                let before = before?;
                before.provenance.clone().or_else(|| {
                    (before.properties != properties).then_some(FabricProvenance::Custom)
                })
            });
            let id = if shared && !all_panels {
                let id = unused_id("fabric", template.fabrics.iter().map(|f| f.id.clone()));
                if let Some(optics) = template.fabric_appearance.get(&old_id).cloned() {
                    template.fabric_appearance.insert(id.clone(), optics);
                }
                template.fabrics.push(Fabric {
                    id: id.clone(),
                    name,
                    properties,
                    provenance,
                });
                id
            } else {
                let f = template
                    .fabrics
                    .iter_mut()
                    .find(|f| f.id == old_id)
                    .ok_or("Fabric not found")?;
                f.name = name;
                f.properties = properties;
                f.provenance = provenance;
                old_id
            };
            for (i, p) in template.panels.iter_mut().enumerate() {
                if all_panels || i == index {
                    p.fabric = id.clone();
                }
            }
            selected = Some(panel);
        }
        Command::DuplicateFabric { fabric } => {
            let original = template
                .fabrics
                .iter()
                .find(|f| f.id == fabric)
                .cloned()
                .ok_or("Fabric not found")?;
            let id = unused_id("fabric", template.fabrics.iter().map(|f| f.id.clone()));
            if let Some(optics) = template.fabric_appearance.get(&fabric).cloned() {
                template.fabric_appearance.insert(id.clone(), optics);
            }
            template.fabrics.push(Fabric {
                id,
                name: format!("{} copy", original.name),
                properties: original.properties,
                provenance: original.provenance,
            });
        }
        Command::AssignFabric { panels, fabric } => {
            if !template.fabrics.iter().any(|f| f.id == fabric) {
                return Err("Fabric not found".into());
            }
            if panels.is_empty() {
                return Err("Select the pieces to cut from this fabric".into());
            }
            for id in &panels {
                if !template.panels.iter().any(|p| &p.id == id) {
                    return Err(format!("Panel {id} not found"));
                }
            }
            let mut changed = false;
            for p in template
                .panels
                .iter_mut()
                .filter(|p| panels.contains(&p.id))
            {
                changed |= p.fabric != fabric;
                p.fabric = fabric.clone();
            }
            if !changed {
                return Err("Already cut from this fabric".into());
            }
            selected = panels.first().cloned();
        }
        Command::Polygon {
            mut points,
            mut tangents,
            meshing,
            fabric,
            replace,
        } => {
            if !(3..=64).contains(&points.len()) || points.iter().any(|p| !p.is_finite()) {
                return Err("Draw 3 to 64 finite points".into());
            }
            if tangents.is_empty() {
                tangents.resize(points.len(), DVec2::ZERO);
            }
            if tangents.len() != points.len() || tangents.iter().any(|p| !p.is_finite()) {
                return Err("Invalid drawing tangents".into());
            }
            let lo = points
                .iter()
                .copied()
                .fold(DVec2::splat(f64::INFINITY), DVec2::min);
            for p in &mut points {
                *p -= lo;
            }
            let size = points.iter().copied().fold(DVec2::ZERO, DVec2::max);
            let area: f64 = (0..points.len())
                .map(|i| points[i].perp_dot(points[(i + 1) % points.len()]))
                .sum();
            if area < 0. {
                points.reverse();
                tangents.reverse();
                for t in &mut tangents {
                    *t = -*t;
                }
            }
            if replace {
                template.name = "Custom garment".into();
                template.panels.clear();
                template.seams.clear();
            }
            let id = unused_panel_id(&template);
            let curves = (0..points.len())
                .filter_map(|i| {
                    let j = (i + 1) % points.len();
                    (tangents[i].length_squared() + tangents[j].length_squared() > 1e-20).then(
                        || {
                            (
                                format!("edge_{}", i + 1),
                                [points[i] + tangents[i], points[j] - tangents[j]],
                            )
                        },
                    )
                })
                .collect();
            template.panels.push(Panel {
                id: id.clone(),
                name: id.clone(),
                pattern: Pattern {
                    width: size.x,
                    height: size.y,
                    nx: 1,
                    ny: 1,
                },
                polygon: Some(PolygonPattern {
                    edges: (0..points.len())
                        .map(|i| format!("edge_{}", i + 1))
                        .collect(),
                    points,
                    subdivisions: 0,
                    meshing: Some(meshing),
                    curves,
                    holes: vec![],
                    lines: vec![],
                    target_lengths: Default::default(),
                    seam_allowances: Default::default(),
                    notches: Default::default(),
                    corner_treatments: Default::default(),
                }),
                fabric,
                grain_degrees: 90.,
                placement: Placement {
                    translation: if let Some(first) = template.panels.first() {
                        let delta = lo - layout(&template, 0);
                        first.placement.translation + DVec3::new(delta.x, -delta.y, 0.12)
                    } else {
                        DVec3::new(-size.x * 0.5, 1.5, 0.45)
                    },
                    ..Default::default()
                },
                pins: vec![],
                pin_points: vec![],
                cutting: Default::default(),
                layout_2d: Some(lo),
                layout_rotation_degrees: 0.,
            });
            normalize(template.panels.last_mut().unwrap());
            template.version = 2;
            selected = Some(id);
        }
        Command::Place { panel, placement } => {
            template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?
                .placement = placement;
            selected = Some(panel);
        }
        Command::Arrange {
            panel,
            placement,
            wrap,
        } => {
            if let Some(w) = &wrap {
                w.validate()?;
            }
            template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?
                .placement = placement;
            match wrap {
                Some(w) => {
                    template.panel_wraps.insert(panel.clone(), w);
                }
                None => {
                    template.panel_wraps.remove(&panel);
                }
            }
            selected = Some(panel);
        }
        Command::PlaceGroup {
            panels,
            pivot,
            translation,
            rotation,
        } => {
            if panels.is_empty() || panels.len() > template.panels.len() {
                return Err("Select existing panels for group placement".into());
            }
            let mut seen = std::collections::BTreeSet::new();
            for id in &panels {
                if !seen.insert(id) {
                    return Err("Group placement contains a duplicate panel".into());
                }
                let panel = template
                    .panels
                    .iter_mut()
                    .find(|p| &p.id == id)
                    .ok_or("Group placement panel not found")?;
                panel.placement =
                    transform_placement(&panel.placement, pivot, translation, rotation)?;
            }
            selected = panels.first().cloned();
        }
        Command::Shape { panel, polygon } => {
            let index = template
                .panels
                .iter()
                .position(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let origin = layout(&template, index);
            let old = template.panels[index]
                .polygon
                .clone()
                .ok_or("Convert the rectangular pattern before editing")?;
            if polygon.edges != old.edges || polygon.points.len() != old.points.len() {
                return Err("Named boundaries must stay stable".into());
            }
            let mut removed_interior: Vec<String> = old
                .lines
                .iter()
                .filter(|l| !polygon.lines.iter().any(|n| n.id == l.id))
                .map(|l| l.id.clone())
                .collect();
            for hole in &old.holes {
                for edge in &hole.edges {
                    if !polygon
                        .holes
                        .iter()
                        .any(|h| h.edges.iter().any(|e| e == edge))
                    {
                        removed_interior.push(edge.clone());
                    }
                }
            }
            if let Some(edge) = removed_interior
                .iter()
                .find(|e| seam_uses(&template, &panel, e))
            {
                return Err(format!(
                    "Remove the seam on boundary {edge} before deleting it"
                ));
            }
            let p = &mut template.panels[index];
            let n = old.points.len();
            let mut changed_edges = std::collections::BTreeSet::new();
            for i in 0..n {
                let j = (i + 1) % n;
                let e = &old.edges[i];
                if old.points[i] != polygon.points[i]
                    || old.points[j] != polygon.points[j]
                    || old.curves.get(e) != polygon.curves.get(e)
                {
                    changed_edges.insert(e.clone());
                }
            }
            let mut caller_moved_pts = std::collections::BTreeSet::new();
            for old_l in &old.lines {
                if let Some(new_l) = polygon.lines.iter().find(|l| l.id == old_l.id) {
                    if old_l.points.len() != new_l.points.len() {
                        for pi in 0..new_l.points.len() {
                            caller_moved_pts.insert((old_l.id.clone(), pi));
                        }
                    } else {
                        for (pi, (&a, &b)) in old_l.points.iter().zip(&new_l.points).enumerate() {
                            if a != b {
                                caller_moved_pts.insert((old_l.id.clone(), pi));
                            }
                        }
                    }
                }
            }
            let attachments = if !changed_edges.is_empty() {
                shapes::capture_edge_attachments(&old, |e| changed_edges.contains(e), true)?
            } else {
                Vec::new()
            };
            p.layout_2d = Some(origin);
            p.polygon = Some(polygon);
            normalize(p);
            if !attachments.is_empty()
                && let Some(poly) = p.polygon.as_mut()
            {
                reattach_edited_edges(poly, &attachments, |lid, pi| {
                    caller_moved_pts.contains(&(lid.to_string(), pi))
                })?;
            }
            prune_archived_boundaries(&mut template, &panel, &removed_interior);
            selected = Some(panel);
        }
        Command::Dimensions {
            panel,
            width,
            height,
        } => {
            if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
                return Err("Dimensions must be positive finite values".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            if p.polygon.is_some() {
                resize_rectangle(p, width, height)?;
                normalize(p);
            }
            // Re-assert the requested size after normalization: the stored value
            // must be the exact input, never a rounded copy of the contour.
            p.pattern.width = width;
            p.pattern.height = height;
            selected = Some(panel);
        }
        Command::Anchor {
            panel,
            anchor,
            position,
        } => {
            if !position.is_finite() {
                return Err("Point coordinates must be finite".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            // Absolute coordinates are assigned directly, never reconstructed
            // from a delta, so the typed value is stored bit-for-bit.
            remap_anchors(p, &[anchor], |_| position)?;
            // Re-basing the local origin keeps every untouched point at the same
            // board and world position, exactly like a dragged contour edit.
            normalize(p);
            selected = Some(panel);
        }
        Command::MovePoints {
            panel,
            points,
            delta,
        } => {
            if !delta.is_finite() {
                return Err("Move delta must be finite".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            remap_anchors(p, &points, |point| point + delta)?;
            normalize(p);
            selected = Some(panel);
        }
        Command::StyleLine {
            moves,
            bends,
            scales,
        } => {
            if moves.is_empty() && bends.is_empty() && scales.is_empty() {
                return Err("The style line did not change".into());
            }
            let amount = |d: DVec2| d.is_finite() && d.length() <= 10.;
            if moves.iter().any(|m| !amount(m.2))
                || bends.iter().any(|b| !amount(b.2))
                || scales.iter().any(|s| !(0.05..=20.).contains(&s.2))
            {
                return Err("Change the style line by a finite amount".into());
            }
            // Edges whose length may change, by panel.
            let mut changed: std::collections::BTreeSet<(String, String)> = Default::default();
            let mut touched: Vec<String> = vec![];
            let index_of = |template: &GarmentTemplate, panel: &str| {
                template
                    .panels
                    .iter()
                    .position(|p| p.id == panel)
                    .ok_or_else(|| format!("Panel {panel} not found"))
            };
            let edge_of = |panel: &Panel, edge: &str| -> Result<(usize, usize), String> {
                let poly = panel
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                let i = poly
                    .edges
                    .iter()
                    .position(|e| e == edge)
                    .ok_or("Only the outline's edges are style lines")?;
                Ok((i, (i + 1) % poly.points.len()))
            };
            for (panel, points, delta) in moves {
                let k = index_of(&template, &panel)?;
                let p = &mut template.panels[k];
                let poly = p
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                let n = poly.points.len();
                for &point in &points {
                    if point < n {
                        changed.insert((panel.clone(), poly.edges[point].clone()));
                        changed.insert((panel.clone(), poly.edges[(point + n - 1) % n].clone()));
                    }
                }
                remap_anchors(p, &points, |q| q + delta)?;
                touched.push(panel);
            }
            for (panel, edge, delta) in bends {
                let k = index_of(&template, &panel)?;
                let p = &mut template.panels[k];
                let (i, j) = edge_of(p, &edge)?;
                let poly = p
                    .polygon
                    .as_mut()
                    .ok_or("This panel has no editable contour")?;
                let att = shapes::capture_edge_attachments(poly, |e| e == edge, false)?;
                let (a, b) = (poly.points[i], poly.points[j]);
                let controls = poly
                    .curves
                    .entry(edge.clone())
                    .or_insert([a + (b - a) / 3., a + (b - a) * (2. / 3.)]);
                controls[0] += delta;
                controls[1] += delta;
                reattach_edited_edges(poly, &att, |_, _| false)?;
                changed.insert((panel.clone(), edge));
                touched.push(panel);
            }
            for (panel, edge, scale) in scales {
                let k = index_of(&template, &panel)?;
                let p = &mut template.panels[k];
                let (i, j) = edge_of(p, &edge)?;
                let poly = p
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                let n = poly.points.len();
                let (a, b) = (poly.points[i], poly.points[j]);
                let middle = (a + b) * 0.5;
                let handles = poly.curves.get(&edge).copied();
                let scale_edges: std::collections::BTreeSet<String> = [i, (i + n - 1) % n, j]
                    .into_iter()
                    .map(|e| poly.edges[e].clone())
                    .collect();
                let att =
                    shapes::capture_edge_attachments(poly, |e| scale_edges.contains(e), true)?;
                for e in [i, (i + n - 1) % n, j] {
                    changed.insert((panel.clone(), poly.edges[e].clone()));
                }
                remap_anchors_raw(p, &[i, j], |q| middle + (q - middle) * scale)?;
                // The edge's own handles scale with it, so its curve keeps its shape.
                if let Some([c, d]) = handles
                    && let Some(poly_mut) = p.polygon.as_mut()
                {
                    poly_mut.curves.insert(
                        edge,
                        [middle + (c - middle) * scale, middle + (d - middle) * scale],
                    );
                }
                if let Some(poly_mut) = p.polygon.as_mut() {
                    reattach_edited_edges(poly_mut, &att, |_, _| false)?;
                }
                touched.push(panel);
            }
            touched.sort();
            touched.dedup();
            for panel in &touched {
                let k = index_of(&template, panel)?;
                normalize(&mut template.panels[k]);
            }
            for seam in &mut template.seams {
                if seam.references().any(|r| {
                    r.edge
                        .as_ref()
                        .is_some_and(|e| changed.contains(&(r.panel.clone(), e.clone())))
                }) {
                    seam.allow_ease = true;
                }
            }
            selected = touched.into_iter().next();
        }
        Command::MovePointGroups {
            groups,
            board_delta,
        } => {
            if !board_delta.is_finite() || groups.is_empty() {
                return Err("Select points and use a finite move delta".into());
            }
            // Freeze derived board origins before any panel changes its extent.
            let origins: Vec<_> = (0..source.panels.len())
                .map(|i| layout(source, i))
                .collect();
            for (p, origin) in template.panels.iter_mut().zip(origins) {
                p.layout_2d = Some(origin);
            }
            let mut seen = std::collections::BTreeSet::new();
            for (id, points) in groups {
                if !seen.insert(id.clone()) {
                    return Err("A panel may occur only once in a point move".into());
                }
                let index = template
                    .panels
                    .iter()
                    .position(|p| p.id == id)
                    .ok_or("Panel not found")?;
                let origin = layout(&template, index);
                let p = &mut template.panels[index];
                p.layout_2d = Some(origin);
                let delta = rotate_2d(board_delta, -p.layout_rotation_degrees);
                remap_anchors(p, &points, |point| point + delta)?;
                normalize(p);
            }
        }
        Command::Nudge {
            panel,
            points,
            delta_mm,
        } => {
            if !delta_mm.is_finite() {
                return Err("Nudge step must be finite".into());
            }
            // Metric steps convert once, by division, so 1 mm and 10 mm are the
            // exact f64 0.001 and 0.01.
            let delta = delta_mm / 1000.0;
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            remap_anchors(p, &points, |point| point + delta)?;
            normalize(p);
            selected = Some(panel);
        }
        Command::SplitBoundary { panel, edge, at_m } => {
            let index = apply_split_boundary(source, &mut template, &panel, &edge, at_m, None)?;
            selected = Some(panel);
            new_point = Some(index);
        }
        Command::CutAndExtend {
            panel,
            line,
            at_start,
            edge,
            at_m,
        } => {
            if !at_m.is_finite() || at_m < 0. {
                return Err("Insert position must be a positive finite length".into());
            }
            topology::line_unsewn(&template, &panel, &line)?;
            const CORNER_SNAP_M: f64 = 2e-6;
            let (pre_split_extended_end, existing_corner) = {
                let p = template
                    .panels
                    .iter()
                    .find(|p| p.id == panel)
                    .ok_or("Panel not found")?;
                let polygon = p
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                let l = polygon
                    .lines
                    .iter()
                    .find(|l| l.id == line)
                    .ok_or("Internal line not found")?;
                if l.closed {
                    return Err("A closed shape has no ends to extend".into());
                }
                let end = crate::garment::lines2d::extended_end(polygon, &line, at_start)?;
                let existing = if let Some(edge_idx) = polygon.edges.iter().position(|e| e == &edge)
                    && let Ok(current) = edge_length(polygon, &edge)
                {
                    let n = polygon.points.len();
                    let next_idx = (edge_idx + 1) % n;
                    let tol = 2.0 * crate::garment::curves::FLATNESS_M;
                    if at_m <= CORNER_SNAP_M && end.distance(polygon.points[edge_idx]) <= tol {
                        Some(edge_idx)
                    } else if (current - at_m).abs() <= CORNER_SNAP_M
                        && end.distance(polygon.points[next_idx]) <= tol
                    {
                        Some(next_idx)
                    } else {
                        None
                    }
                } else {
                    None
                };
                (end, existing)
            };
            let index = if let Some(corner_index) = existing_corner {
                let polygon = template
                    .panels
                    .iter_mut()
                    .find(|p| p.id == panel)
                    .ok_or("Panel not found")?
                    .polygon
                    .as_mut()
                    .ok_or("This panel has no editable contour")?;
                let corner = polygon.points[corner_index];
                let l = polygon
                    .lines
                    .iter_mut()
                    .find(|l| l.id == line)
                    .ok_or("Internal line not found")?;
                let k = if at_start { 0 } else { l.points.len() - 1 };
                l.points[k] = corner;
                l.samples()?;
                corner_index
            } else {
                apply_split_boundary(
                    source,
                    &mut template,
                    &panel,
                    &edge,
                    at_m,
                    Some((&line, at_start, pre_split_extended_end)),
                )?
            };
            prune_archived_boundaries(&mut template, &panel, &[line]);
            selected = Some(panel);
            new_point = Some(index);
        }
        Command::DartCutSew {
            panel,
            edge,
            left_t,
            right_t,
            apex,
        } => {
            if !left_t.is_finite()
                || !right_t.is_finite()
                || left_t <= 0.01
                || right_t >= 0.99
                || right_t - left_t < 0.005
                || !apex.is_finite()
            {
                return Err(
                    "Dart requires two distinct interior edge stations and a finite apex".into(),
                );
            }
            // All chain segments count, including tails and trimmed/reversed sides.
            let sewn = seam_uses(&template, &panel, &edge);
            if template
                .mirror_links
                .iter()
                .any(|l| l.a == panel || l.b == panel)
            {
                return Err("Unlink the mirrored pair before cutting a dart".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Dart panel not found")?;
            let polygon = p
                .polygon
                .as_mut()
                .ok_or("Dart requires an editable physical polygon")?;
            let i = polygon
                .edges
                .iter()
                .position(|name| name == &edge)
                .ok_or("Dart source edge not found")?;
            if polygon.curves.contains_key(&edge) || polygon.target_lengths.contains_key(&edge) {
                return Err(
                    "Dart on a curved or annotated boundary needs explicit reference remapping"
                        .into(),
                );
            }
            let a = polygon.points[i];
            let b = polygon.points[(i + 1) % polygon.points.len()];
            let delta = b - a;
            let length = delta.length();
            if length < 0.02 {
                return Err("Dart source edge must be at least 20 mm".into());
            }
            let left = a.lerp(b, left_t);
            let right = a.lerp(b, right_t);
            let intake = left.distance(right);
            if !(0.003..=0.15).contains(&intake) {
                return Err("Dart intake must be between 3 and 150 mm".into());
            }
            let inward = DVec2::new(-delta.y, delta.x) / length;
            let mid = (left + right) * 0.5;
            let height = (apex - mid).dot(inward);
            if !(0.008..=0.5).contains(&height) || (apex - mid).dot(delta / length).abs() > 1e-6 {
                return Err(
                    "Dart apex must lie 8–500 mm inward on the intake perpendicular bisector"
                        .into(),
                );
            }
            if !polygon.holes.is_empty() || !polygon.lines.is_empty() {
                if polygon.lines.is_empty() {
                    return Err(
                        "Darts on existing holes/internal lines need topology-aware migration"
                            .into(),
                    );
                }
                let mut names: Vec<String> = polygon
                    .lines
                    .iter()
                    .map(|l| format!("'{}'", l.id))
                    .collect();
                names.sort();
                return Err(format!(
                    "Darts on existing holes/internal lines need topology-aware migration ({})",
                    names.join(", ")
                ));
            }
            let suffix = unused_id("dart", template.seams.iter().map(|s| s.id.clone()));
            let first = format!("{suffix}_leg_a");
            let second = format!("{suffix}_leg_b");
            let trailing = format!("{suffix}_after");
            if [&first, &second, &trailing]
                .iter()
                .any(|candidate| polygon.edges.contains(candidate))
            {
                return Err("Dart edge identifier collision".into());
            }
            let before = polygon.clone();
            // Notches keep their place along the material on either side of the mouth.
            let mut moved_notches = vec![];
            if let Some(notches) = polygon.notches.remove(&edge) {
                let (mut kept, mut after) = (vec![], vec![]);
                for mut notch in notches {
                    let old = notch.at;
                    let clearance = markings::end_clearance(&notch) / length;
                    if notch.at < left_t - clearance {
                        notch.at /= left_t;
                        moved_notches.push((old, edge.clone(), notch.at));
                        kept.push(notch);
                    } else if notch.at > right_t + clearance {
                        notch.at = (notch.at - right_t) / (1. - right_t);
                        moved_notches.push((old, trailing.clone(), notch.at));
                        after.push(notch);
                    } else {
                        return Err(
                            "A notch lies in or within 1 mm of the dart mouth; move it first"
                                .into(),
                        );
                    }
                }
                for (target, list) in [(edge.clone(), kept), (trailing.clone(), after)] {
                    if !list.is_empty() {
                        polygon.notches.insert(target, list);
                    }
                }
            }
            // Both dart legs and the boundary after the mouth inherit the source edge's
            // seam allowance so the cutting contour keeps the allowance along both legs.
            if let Some(width) = polygon.seam_allowances.get(&edge).copied() {
                polygon.seam_allowances.insert(first.clone(), width);
                polygon.seam_allowances.insert(second.clone(), width);
                polygon.seam_allowances.insert(trailing.clone(), width);
            }
            // Place matching slit notches near the dart mouth on both dart legs, offset
            // `DART_MOUTH_NOTCH_OFFSET_M` (2 mm) from each mouth corner along the leg.
            let leg_length = left.distance(apex);
            let mouth_t = markings::DART_MOUTH_NOTCH_OFFSET_M / leg_length;
            polygon.notches.insert(
                first.clone(),
                vec![Notch::new(
                    mouth_t,
                    markings::DART_MOUTH_NOTCH_LENGTH_M,
                    NotchKind::Slit,
                )],
            );
            polygon.notches.insert(
                second.clone(),
                vec![Notch::new(
                    1. - mouth_t,
                    markings::DART_MOUTH_NOTCH_LENGTH_M,
                    NotchKind::Slit,
                )],
            );
            polygon.points.splice((i + 1)..(i + 1), [left, apex, right]);
            polygon.edges.splice(
                (i + 1)..(i + 1),
                [first.clone(), second.clone(), trailing.clone()],
            );
            normalize(p);
            if sewn {
                // The seam on the boundary is shared between the stretches either side of
                // the mouth; the other side's stretch facing the mouth is left unsewn.
                let pieces = [
                    Piece::to([0., left_t], &edge, [0., 1.]),
                    Piece::removed([left_t, right_t]),
                    Piece::to([right_t, 1.], &trailing, [0., 1.]),
                ];
                let done = rewrite::remap_boundary(
                    &mut template.seams,
                    &panel,
                    &edge,
                    &pieces,
                    &|r| sewn_edit::ref_length(source, r),
                    &sewn_edit::part_id,
                )?;
                sewn_edit::carry_seam_data(&mut template, &done)?;
            }
            prune_archived_seams(&mut template, |s| {
                s.references()
                    .any(|r| r.panel == panel && r.edge.as_deref() == Some(edge.as_str()))
            });
            if let Some(grading) = template.grading.as_mut() {
                apply_grading::rules_for_points_on_edge(
                    grading,
                    &panel,
                    &before,
                    &edge,
                    &[
                        (first.clone(), left_t),
                        (second.clone(), (left_t + right_t) * 0.5),
                        (trailing.clone(), right_t),
                    ],
                )?;
                apply_grading::remap_notch_rules(grading, &panel, |e, at| {
                    moved_notch(&moved_notches, &edge, e, at)
                });
            }
            sewn_edit::split_measurements(&mut template, &panel, &edge, &trailing);
            // The original sew side before the first leg retains its name.
            template.seams.push(SeamSpec {
                id: suffix,
                a: BoundaryRef {
                    panel: panel.clone(),
                    side: crate::garment::seam::Side::Top,
                    edge: Some(first),
                    range: [0., 1.],
                    reversed: false,
                },
                b: BoundaryRef {
                    panel: panel.clone(),
                    side: crate::garment::seam::Side::Top,
                    edge: Some(second),
                    range: [0., 1.],
                    reversed: false,
                },
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: true,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
                allow_ease: false,
            });
            selected = Some(panel);
        }
        Command::RemovePoint { panel, point } => {
            let before = template
                .panels
                .iter()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?
                .polygon
                .clone()
                .ok_or("This panel has no editable contour")?;
            let count = before.points.len();
            if count <= 3 {
                return Err("A contour needs at least three points".into());
            }
            if point >= count {
                return Err("Point index out of range".into());
            }
            let previous = (point + count - 1) % count;
            let next = (point + 1) % count;
            let removed = before.points[point];
            let incoming = before.edges[previous].clone();
            let outgoing = before.edges[point].clone();
            let (a, b) = (before.points[previous], before.points[next]);
            let (curve_in, curve_out) = (
                before.curves.get(&incoming).copied(),
                before.curves.get(&outgoing).copied(),
            );
            let (len_in, len_out) = (
                edge_length(&before, &incoming)?,
                edge_length(&before, &outgoing)?,
            );
            let sewn =
                seam_uses(&template, &panel, &incoming) || seam_uses(&template, &panel, &outgoing);
            let marked = |map: &dyn Fn(&str) -> bool| map(&incoming) || map(&outgoing);
            let has_notches = marked(&|e| before.notches.contains_key(e));
            let has_targets = marked(&|e| before.target_lengths.contains_key(e));
            // The joined boundary when it traces both old ones: `Some(None)` a straight line,
            // `Some(Some((controls, t)))` one cubic through the removed point at parameter t.
            let joined: Option<Option<([DVec2; 2], f64)>> = if curve_in.is_none()
                && curve_out.is_none()
            {
                let d = b - a;
                let along = (removed - a).dot(d);
                let off = (removed - a).perp_dot(d).abs() / d.length().max(1e-300);
                (along > 0. && along < d.length_squared() && off <= STRAIGHT_JOIN_M).then_some(None)
            } else {
                let left = curve_in.map_or_else(
                    || sewn_edit::line_cubic(a, removed),
                    |[c, d]| [a, c, d, removed],
                );
                let right = curve_out.map_or_else(
                    || sewn_edit::line_cubic(removed, b),
                    |[c, d]| [removed, c, d, b],
                );
                match sewn_edit::rejoin(left, right, CURVE_JOIN_M) {
                    Some((cubic, t)) => {
                        // Keep the sampled length of the two boundaries exactly.
                        let fixed = [2, 1]
                            .into_iter()
                            .filter_map(|h| {
                                sewn_edit::match_flat_length(cubic, h, len_in + len_out)
                            })
                            .min_by(|x, y| {
                                let moved = |c: &[DVec2; 4]| {
                                    c[1].distance(cubic[1]) + c[2].distance(cubic[2])
                                };
                                moved(x).total_cmp(&moved(y))
                            });
                        match fixed {
                            Some(fixed) => Some(Some(([fixed[1], fixed[2]], t))),
                            None if sewn || has_notches || has_targets => {
                                return Err(
                                        "The joined curve would not keep this point's boundary lengths exactly; delete the seam, notches or target first"
                                            .into(),
                                    );
                            }
                            None => Some(Some(([cubic[1], cubic[2]], t))),
                        }
                    }
                    None => None,
                }
            };
            if joined.is_none() && (sewn || has_notches || has_targets) {
                return Err(
                    "This point's boundaries do not continue one straight line or one curve, so removing it would change their sewn length, notches or target; delete those first"
                        .into(),
                );
            }
            if joined.is_none() && (curve_in.is_some() || curve_out.is_some()) {
                return Err("Remove the Bézier handles before deleting this point".into());
            }
            if before.seam_allowances.get(&incoming) != before.seam_allowances.get(&outgoing) {
                return Err(
                    "This point's boundaries have different seam allowances; make them equal first"
                        .into(),
                );
            }
            let joined_target = match (
                before.target_lengths.get(&incoming),
                before.target_lengths.get(&outgoing),
            ) {
                (Some(x), Some(y)) => Some(x + y),
                (None, None) => None,
                _ => {
                    return Err(
                        "Only one of this point's boundaries has a target length; set or clear both first"
                            .into(),
                    );
                }
            };
            let whole = len_in + len_out;
            let f = len_in / whole;
            let incident_att: Vec<shapes::EdgeTouchAttachment> = if !before.lines.is_empty() {
                shapes::capture_edge_attachments(&before, |e| e == incoming || e == outgoing, true)?
                    .into_iter()
                    .filter_map(|mut att| {
                        let pt = before
                            .lines
                            .iter()
                            .find(|l| l.id == att.line_id)?
                            .points
                            .get(att.point_idx)
                            .copied()?;
                        if pt.distance(a) <= 1e-12 || pt.distance(b) <= 1e-12 {
                            return None;
                        }
                        let combined_frac = if att.edge == incoming {
                            att.fraction * f
                        } else {
                            f + att.fraction * (1.0 - f)
                        };
                        att.edge = incoming.clone();
                        att.fraction = combined_frac.clamp(0.0, 1.0);
                        Some(att)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let remove_att = if joined.is_some() {
                incident_att.clone()
            } else {
                Vec::new()
            };
            // Also capture curved/interior sample touches on the deleted incoming/outgoing edges
            // when removing a non-joined corner (e.g. a curved line grazing a reflex corner).
            let incident_sample_touches: Vec<(String, DVec2)> =
                if joined.is_none() && !before.lines.is_empty() {
                    let in_pts = before.edge_points(previous)?;
                    let out_pts = before.edge_points(point)?;
                    let mut out = Vec::new();
                    for line in &before.lines {
                        for &pt in &line.samples()? {
                            if pt.distance(a) <= 1e-12 || pt.distance(b) <= 1e-12 {
                                continue;
                            }
                            let d_in = shapes::project_onto_polyline(&in_pts, pt).0;
                            let d_out = shapes::project_onto_polyline(&out_pts, pt).0;
                            if d_in.min(d_out) <= shapes::CURVE_TOUCH_TOL_M {
                                out.push((line.id.clone(), pt));
                            }
                        }
                    }
                    out
                } else {
                    Vec::new()
                };
            let mut moved_notches = vec![];
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            {
                let polygon = p
                    .polygon
                    .as_mut()
                    .ok_or("This panel has no editable contour")?;
                polygon.points.remove(point);
                // The outgoing name disappears with its point; the incoming name
                // becomes the rejoined boundary.
                polygon.edges.remove(point);
                polygon.curves.remove(&outgoing);
                match joined {
                    Some(Some((controls, _))) => {
                        polygon.curves.insert(incoming.clone(), controls);
                    }
                    _ => {
                        polygon.curves.remove(&incoming);
                    }
                }
                polygon.seam_allowances.remove(&outgoing);
                polygon.corner_treatments.remove(&outgoing);
                polygon.target_lengths.remove(&outgoing);
                if let Some(target) = joined_target {
                    polygon.target_lengths.insert(incoming.clone(), target);
                }
                // Notches keep their distance along the material.
                let mut list = vec![];
                for (edge, share, offset) in [(&incoming, f, 0.), (&outgoing, 1. - f, f)] {
                    for mut notch in polygon.notches.remove(edge).unwrap_or_default() {
                        let old = notch.at;
                        notch.at = offset + notch.at * share;
                        moved_notches.push((edge.clone(), old, notch.at));
                        list.push(notch);
                    }
                }
                if !list.is_empty() {
                    polygon.notches.insert(incoming.clone(), list);
                }
            }
            // A pin on the removed vertex cannot survive that vertex.
            p.pin_points.retain(|pin| pin.distance(removed) >= 1e-9);
            let shift = normalize_with_shift(p);
            if !remove_att.is_empty()
                && let Some(polygon) = p.polygon.as_mut()
            {
                reattach_edited_edges(polygon, &remove_att, |_, _| false)?;
            } else if joined.is_none()
                && (!incident_att.is_empty() || !incident_sample_touches.is_empty())
                && let Some(polygon) = p.polygon.as_ref()
            {
                // Removing a genuine corner moves the outline: if a touching line stayed inside
                // a newly expanded reflex corner (at an anchor or along a curved sample), refuse
                // clearly naming the line instead of silently detaching it.
                let outer = polygon.outer_points()?;
                let dist_to_outer = |pt: DVec2| -> f64 {
                    (0..outer.len())
                        .map(|k| {
                            let (p0, p1) = (outer[k], outer[(k + 1) % outer.len()]);
                            let ab = p1 - p0;
                            let len2 = ab.length_squared();
                            let t = if len2 > 0.0 {
                                ((pt - p0).dot(ab) / len2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            pt.distance(p0 + ab * t)
                        })
                        .fold(f64::INFINITY, f64::min)
                };
                let mut detached: std::collections::BTreeSet<&str> =
                    std::collections::BTreeSet::new();
                for att in &incident_att {
                    if let Some(line) = polygon.lines.iter().find(|l| l.id == att.line_id)
                        && let Some(&pt) = line.points.get(att.point_idx)
                        && dist_to_outer(pt) > 1e-9
                    {
                        detached.insert(&att.line_id);
                    }
                }
                for (line_id, old_pt) in &incident_sample_touches {
                    if dist_to_outer(*old_pt + shift) > 1e-9 {
                        detached.insert(line_id.as_str());
                    }
                }
                if !detached.is_empty() {
                    let names = detached
                        .into_iter()
                        .map(|n| format!("'{n}'"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(format!(
                        "Boundary edit breaks internal line {names}: removing this point detaches it from the outline"
                    ));
                }
            }
            if p.cutting.fold_edge.as_deref() == Some(outgoing.as_str()) {
                p.cutting.fold_edge = Some(incoming.clone());
            }
            if sewn {
                for (edge, range) in [(&incoming, [0., f]), (&outgoing, [f, 1.])] {
                    let done = rewrite::remap_boundary(
                        &mut template.seams,
                        &panel,
                        edge,
                        &[Piece::to([0., 1.], &incoming, range)],
                        &|r| sewn_edit::ref_length(source, r),
                        &sewn_edit::part_id,
                    )?;
                    sewn_edit::carry_seam_data(&mut template, &done)?;
                }
            }
            prune_archived_seams(&mut template, |s| {
                s.references().any(|r| {
                    r.panel == panel
                        && (r.edge.as_deref() == Some(incoming.as_str())
                            || r.edge.as_deref() == Some(outgoing.as_str()))
                })
            });
            if let Some(grading) = template.grading.as_mut() {
                apply_grading::rules_after_join(
                    grading,
                    &panel,
                    &before,
                    &incoming,
                    &outgoing,
                    joined.flatten().map(|(_, t)| t),
                )?;
                apply_grading::remap_notch_rules(grading, &panel, |e, at| {
                    moved_notches
                        .iter()
                        .find(|(edge, old, _)| {
                            edge == e && (old - at).abs() <= crate::garment::grading::NOTCH_MATCH
                        })
                        .map(|(_, _, new)| (incoming.clone(), *new))
                        .or_else(|| {
                            if e == incoming {
                                Some((incoming.clone(), at * f))
                            } else if e == outgoing {
                                Some((incoming.clone(), f + at * (1. - f)))
                            } else {
                                None
                            }
                        })
                });
            }
            sewn_edit::join_measurements(&mut template, &panel, &incoming, &outgoing)?;
            selected = Some(panel);
        }
        Command::CurvePoint {
            panel,
            anchor,
            curved,
        } => {
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let polygon = p
                .polygon
                .as_mut()
                .ok_or("This panel has no editable contour")?;
            let count = polygon.points.len();
            if anchor >= count {
                return Err("Point index out of range".into());
            }
            let previous = (anchor + count - 1) % count;
            let outgoing = polygon.edges[anchor].clone();
            let incoming = polygon.edges[previous].clone();
            let curve_pt_att = if !curved {
                shapes::capture_edge_attachments(
                    polygon,
                    |e| (e == outgoing || e == incoming) && polygon.curves.contains_key(e),
                    false,
                )?
            } else {
                Vec::new()
            };
            for (name, start) in [(&outgoing, anchor), (&incoming, previous)] {
                if curved {
                    if !polygon.curves.contains_key(name) {
                        let a = polygon.points[start];
                        let b = polygon.points[(start + 1) % count];
                        // Collinear controls at 1/3 and 2/3 trace the straight
                        // segment exactly, so becoming a curve changes nothing.
                        polygon
                            .curves
                            .insert(name.clone(), [a.lerp(b, 1. / 3.), a.lerp(b, 2. / 3.)]);
                    }
                } else {
                    polygon.curves.remove(name);
                }
            }
            normalize(p);
            if !curve_pt_att.is_empty()
                && let Some(polygon) = p.polygon.as_mut()
            {
                reattach_edited_edges(polygon, &curve_pt_att, |_, _| false)?;
            }
            selected = Some(panel);
        }
        Command::TargetLength {
            panel,
            edge,
            target_m,
        } => {
            if !target_m.is_finite() || target_m < 0. {
                return Err("Target length must be a positive finite value".into());
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let index = p
                .polygon
                .as_ref()
                .ok_or("This panel has no editable contour")?
                .edges
                .iter()
                .position(|name| name == &edge)
                .ok_or("Boundary not found")?;
            if target_m == 0. {
                // Clearing a specification never moves geometry.
                p.polygon.as_mut().unwrap().target_lengths.remove(&edge);
                selected = Some(panel);
            } else {
                let (count, end, next_edge, target_att, fixed, before_end) = {
                    let polygon = p
                        .polygon
                        .as_ref()
                        .ok_or("This panel has no editable contour")?;
                    let count = polygon.points.len();
                    let end = (index + 1) % count;
                    let next_edge = polygon.edges[end].clone();
                    let target_att = shapes::capture_edge_attachments(
                        polygon,
                        |e| e == edge || e == next_edge,
                        true,
                    )?;
                    (
                        count,
                        end,
                        next_edge,
                        target_att,
                        polygon.points[index],
                        polygon.points[end],
                    )
                };
                let _ = (count, &next_edge);
                for _ in 0..4 {
                    let current = edge_length(p.polygon.as_ref().unwrap(), &edge)?;
                    if current <= 0. {
                        return Err("Boundary has zero length".into());
                    }
                    if (current - target_m).abs() <= target_m * 1e-12 {
                        break;
                    }
                    // The first anchor stays put; the rest of the boundary scales
                    // about it, so the direction is preserved.
                    let factor = target_m / current;
                    let polygon = p.polygon.as_mut().unwrap();
                    let scale = |point: DVec2| fixed + (point - fixed) * factor;
                    polygon.points[end] = scale(polygon.points[end]);
                    if let Some([first, second]) = polygon.curves.get(&edge).copied() {
                        polygon
                            .curves
                            .insert(edge.clone(), [scale(first), scale(second)]);
                    }
                }
                let polygon = p.polygon.as_mut().unwrap();
                let delta = polygon.points[end] - before_end;
                if let Some(controls) = polygon.curves.get_mut(&polygon.edges[end]) {
                    controls[0] += delta;
                }
                follow_pins(p, &[(end, before_end)]);
                normalize(p);
                if !target_att.is_empty()
                    && let Some(polygon) = p.polygon.as_mut()
                {
                    reattach_edited_edges(polygon, &target_att, |_, _| false)?;
                }
                p.polygon
                    .as_mut()
                    .unwrap()
                    .target_lengths
                    .insert(edge, target_m);
                selected = Some(panel);
            }
        }
        Command::SeamAllowance {
            panel,
            edge,
            width_m,
        } => {
            if !width_m.is_finite() || width_m < 0. || width_m > markings::MAX_ALLOWANCE_M {
                return Err(format!(
                    "Seam allowance must be in [0, {} mm]",
                    markings::MAX_ALLOWANCE_M * 1000.
                ));
            }
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let polygon = p
                .polygon
                .as_mut()
                .ok_or("This panel has no editable contour")?;
            if polygon.closed_boundary(&edge).is_none() {
                return Err("Seam allowance needs a named outer or hole boundary".into());
            }
            if width_m == 0. {
                polygon.seam_allowances.remove(&edge);
            } else {
                polygon.seam_allowances.insert(edge, width_m);
            }
            selected = Some(panel);
        }
        Command::SetCornerTreatment {
            panel,
            edge,
            treatment,
        } => {
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let polygon = p
                .polygon
                .as_mut()
                .ok_or("This panel has no editable contour")?;
            if polygon.closed_boundary(&edge).is_none() {
                return Err("Corner treatment needs a named outer or hole boundary".into());
            }
            if treatment == CornerTreatment::Miter {
                polygon.corner_treatments.remove(&edge);
            } else {
                polygon.corner_treatments.insert(edge, treatment);
            }
            polygon.cutting_contour()?;
            selected = Some(panel);
        }
        Command::SetNotch {
            panel,
            edge,
            index,
            notch,
        } => {
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let polygon = p
                .polygon
                .as_mut()
                .ok_or("This panel has no editable contour")?;
            let points = polygon
                .closed_boundary(&edge)
                .ok_or("A notch needs a named outer or hole boundary")?;
            markings::validate_notch(&notch, markings::polyline_length(&points))?;
            let list = polygon.notches.entry(edge).or_default();
            match index {
                Some(i) if i < list.len() => list[i] = notch,
                Some(_) => return Err("Notch index out of range".into()),
                None => list.push(notch),
            }
            selected = Some(panel);
        }
        Command::SetNotchPair {
            panel_a,
            edge_a,
            notch_a,
            panel_b,
            edge_b,
            notch_b,
        } => {
            // Whether each side already has this notch (same kind within 0.5 mm).
            let mut duplicate = [false; 2];
            for (side, (panel_id, edge_name, notch)) in
                [(&panel_a, &edge_a, &notch_a), (&panel_b, &edge_b, &notch_b)]
                    .into_iter()
                    .enumerate()
            {
                let p = template
                    .panels
                    .iter()
                    .find(|p| &p.id == panel_id)
                    .ok_or("Panel not found")?;
                let polygon = p
                    .polygon
                    .as_ref()
                    .ok_or("This panel has no editable contour")?;
                let points = polygon
                    .closed_boundary(edge_name)
                    .ok_or("A notch needs a named outer or hole boundary")?;
                let total_len_m = markings::polyline_length(&points);
                markings::validate_notch(notch, total_len_m)?;
                let has_dup = polygon.notches.get(edge_name).is_some_and(|list| {
                    list.iter().any(|existing| {
                        existing.kind == notch.kind
                            && (existing.at - notch.at).abs() * total_len_m <= 0.0005
                    })
                });
                duplicate[side] = has_dup;
            }
            if duplicate == [true, true] {
                return Err("A matched notch pair is already at this seam position".into());
            }
            // A side that already has the notch keeps it: only the missing side gets one.
            for (_, (panel_id, edge_name, notch)) in
                [(&panel_a, &edge_a, &notch_a), (&panel_b, &edge_b, &notch_b)]
                    .into_iter()
                    .enumerate()
                    .filter(|(side, _)| !duplicate[*side])
            {
                let p = template
                    .panels
                    .iter_mut()
                    .find(|p| &p.id == panel_id)
                    .ok_or("Panel not found")?;
                let polygon = p
                    .polygon
                    .as_mut()
                    .ok_or("This panel has no editable contour")?;
                polygon
                    .notches
                    .entry(edge_name.clone())
                    .or_default()
                    .push(*notch);
            }
            selected = Some(panel_a);
        }
        Command::RemoveNotch { panel, edge, index } => {
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            let polygon = p
                .polygon
                .as_mut()
                .ok_or("This panel has no editable contour")?;
            let list = polygon
                .notches
                .get_mut(&edge)
                .ok_or("This boundary has no notches")?;
            if index >= list.len() {
                return Err("Notch index out of range".into());
            }
            list.remove(index);
            if list.is_empty() {
                polygon.notches.remove(&edge);
            }
            selected = Some(panel);
        }
        Command::Layout { panel, origin } => {
            template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?
                .layout_2d = Some(origin);
            selected = Some(panel);
        }
        Command::BoardTransform {
            panel,
            origin,
            rotation_degrees,
        } => {
            let p = template
                .panels
                .iter_mut()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?;
            if !rotation_degrees.is_finite() {
                return Err("Invalid 2D rotation".into());
            }
            p.layout_2d = Some(origin);
            p.layout_rotation_degrees = rotation_degrees.rem_euclid(360.);
            selected = Some(panel);
        }
        Command::Duplicate { panel } => {
            let mut copy = template
                .panels
                .iter()
                .find(|p| p.id == panel)
                .ok_or("Panel not found")?
                .clone();
            copy.id = unused_panel_id(&template);
            copy.name = format!("{} copy", copy.name);
            copy.placement.translation.x += copy.pattern.width + 0.05;
            let i = template.panels.iter().position(|p| p.id == panel).unwrap();
            copy.layout_2d = Some(layout(&template, i) + DVec2::new(copy.pattern.width + 0.15, 0.));
            for graphic in source.graphics.iter().filter(|g| g.panel_id == panel) {
                let mut graphic = graphic.clone();
                graphic.id = unused_id("graphic", template.graphics.iter().map(|g| g.id.clone()));
                graphic.panel_id = copy.id.clone();
                template.graphics.push(graphic);
            }
            for trim in source.trims.iter().filter(|t| t.panel_id == panel) {
                let mut trim = trim.clone();
                trim.id = unused_id("trim", template.trims.iter().map(|t| t.id.clone()));
                trim.panel_id = copy.id.clone();
                template.trims.push(trim);
            }
            selected = Some(copy.id.clone());
            template.panels.push(copy);
        }
        Command::RemovePanel { panel } => {
            // The last piece goes too: an empty garment is an empty project.
            if !template.panels.iter().any(|p| p.id == panel) {
                return Err("Panel not found".into());
            }
            template.panels.retain(|p| p.id != panel);
            template
                .seams
                .retain(|s| s.references().all(|r| r.panel != panel));
        }
        Command::RemovePanels { panels } => {
            let ids: std::collections::BTreeSet<_> = panels.into_iter().collect();
            if ids.is_empty()
                || ids
                    .iter()
                    .any(|id| !template.panels.iter().any(|p| &p.id == id))
            {
                return Err("Select existing panels to delete".into());
            }
            template.panels.retain(|p| !ids.contains(&p.id));
            template
                .seams
                .retain(|s| s.references().all(|r| !ids.contains(&r.panel)));
        }
        Command::ArchivePanels { panels } => {
            let ids: std::collections::BTreeSet<_> = panels.iter().cloned().collect();
            if ids.is_empty()
                || ids
                    .iter()
                    .any(|id| !template.panels.iter().any(|p| &p.id == id))
            {
                return Err("Select existing panels to archive".into());
            }
            let held = |id: &String| {
                template.pin_targets.iter().any(|p| &p.panel == id)
                    || template.frozen_panels.iter().any(|p| &p.panel == id)
            };
            if ids.iter().any(held) {
                return Err("Release pins and unfreeze the pieces before archiving them".into());
            }
            let ordered: Vec<String> = template
                .panels
                .iter()
                .filter(|p| ids.contains(&p.id))
                .map(|p| p.id.clone())
                .collect();
            let pieces = clipboard::PatternClipboard::capture(&template, &ordered)?;
            let center = clipboard::layout_center(&template, &ordered);
            let names = template
                .panels
                .iter()
                .filter(|p| ids.contains(&p.id))
                .map(|p| p.name.clone())
                .collect();
            let crossing: Vec<SeamSpec> = template
                .seams
                .iter()
                .filter(|s| {
                    s.references().any(|r| ids.contains(&r.panel))
                        && s.references().any(|r| !ids.contains(&r.panel))
                })
                .cloned()
                .collect();
            let crossing_ids: std::collections::BTreeSet<&str> =
                crossing.iter().map(|s| s.id.as_str()).collect();
            let seam_folds = template
                .seam_folds
                .iter()
                .filter(|(id, _)| crossing_ids.contains(id.as_str()))
                .map(|(id, v)| (id.clone(), v.clone()))
                .collect();
            let seam_zippers = template
                .seam_zippers
                .iter()
                .filter(|(id, _)| crossing_ids.contains(id.as_str()))
                .map(|(id, v)| (id.clone(), v.clone()))
                .collect();
            let seam_tears = template
                .seam_tears
                .iter()
                .filter(|(id, _)| crossing_ids.contains(id.as_str()))
                .map(|(id, v)| (id.clone(), v.clone()))
                .collect();
            let seam_strengths = template
                .seam_strengths
                .iter()
                .filter(|(id, _)| crossing_ids.contains(id.as_str()))
                .map(|(id, &v)| (id.clone(), v))
                .collect();
            let inactive_seams = template
                .inactive_seams
                .iter()
                .filter(|id| crossing_ids.contains(id.as_str()))
                .cloned()
                .collect();
            let id = unused_id("archive", template.archive.iter().map(|a| a.id.clone()));
            template.panels.retain(|p| !ids.contains(&p.id));
            template
                .seams
                .retain(|s| s.references().all(|r| !ids.contains(&r.panel)));
            template
                .archive
                .push(crate::garment::template::ArchivedPieces {
                    id,
                    ids: ordered,
                    names,
                    seams: crossing,
                    seam_folds,
                    seam_zippers,
                    seam_tears,
                    seam_strengths,
                    inactive_seams,
                    center,
                    pieces,
                });
        }
        Command::CutAndSew { panel, line } => {
            topology::cut_and_sew(&mut template, &panel, &line)?;
            selected = Some(panel);
        }
        Command::DiamondDart {
            panel,
            center,
            width,
            height,
        } => {
            topology::diamond_dart(&mut template, &panel, center, width, height)?;
            selected = Some(panel);
        }
        Command::ExtendLine {
            panel,
            line,
            at_start,
        } => {
            topology::extend_line(&mut template, &panel, &line, at_start)?;
            selected = Some(panel);
        }
        Command::SplitLine { panel, line, point } => {
            topology::split_line(&mut template, &panel, &line, point)?;
            selected = Some(panel);
        }
        Command::Unfold { panel, edge } => {
            topology::unfold(&mut template, &panel, &edge)?;
            selected = Some(panel);
        }
        Command::MergeAlongSeam { seam } => {
            selected = Some(topology::merge_along_seam(&mut template, &seam)?);
        }
        Command::TrimLine {
            panel,
            line,
            segment,
        } => {
            topology::trim_line(&mut template, &panel, &line, segment)?;
            selected = Some(panel);
        }
        Command::ReplaceOutline { panel, line } => {
            topology::replace_outline(&mut template, &panel, &line)?;
            selected = Some(panel);
        }
        Command::SlashSpread {
            panel,
            line,
            degrees,
            side,
        } => {
            topology::slash_spread(&mut template, &panel, &line, degrees, side)?;
            selected = Some(panel);
        }
        Command::RestoreArchived { id } => {
            let k = template
                .archive
                .iter()
                .position(|a| a.id == id)
                .ok_or("Archived pieces not found")?;
            let entry = template.archive.remove(k);
            let created = entry.pieces.restore(&mut template, entry.center)?;
            let renamed: std::collections::BTreeMap<&String, &String> =
                entry.ids.iter().zip(&created).collect();
            // Sew the pieces back to the ones still on the board, restoring archived per-seam
            // settings under each seam's restored id (or dropping them if the partner is gone or
            // if a stale pre-fix crossing seam is no longer compatible with the surviving board).
            for mut seam in entry.seams {
                let original_id = seam.id.clone();
                for r in seam.references_mut() {
                    if let Some(new) = renamed.get(&r.panel) {
                        r.panel = (*new).clone();
                    }
                }
                let refs_exist = seam.references().all(|r| {
                    let Some(panel) = template.panels.iter().find(|p| p.id == r.panel) else {
                        return false;
                    };
                    match (&r.edge, &panel.polygon) {
                        (Some(edge), Some(poly)) => {
                            poly.edges.iter().any(|e| e == edge)
                                || poly.lines.iter().any(|l| l.id == *edge)
                                || poly.holes.iter().any(|h| h.edges.iter().any(|e| e == edge))
                        }
                        (Some(_), None) => false,
                        (None, None) => true,
                        (None, Some(_)) => false,
                    }
                });
                if !refs_exist {
                    continue;
                }
                let mut trial = template.clone();
                if trial.seams.iter().any(|s| s.id == seam.id) {
                    seam.id = unused_id("seam", trial.seams.iter().map(|s| s.id.clone()));
                }
                let restored_id = seam.id.clone();
                trial.seams.push(seam);
                if let Some(fold) = entry.seam_folds.get(&original_id) {
                    trial.seam_folds.insert(restored_id.clone(), fold.clone());
                }
                if let Some(zipper) = entry.seam_zippers.get(&original_id) {
                    trial
                        .seam_zippers
                        .insert(restored_id.clone(), zipper.clone());
                }
                if let Some(tears) = entry.seam_tears.get(&original_id) {
                    trial.seam_tears.insert(restored_id.clone(), tears.clone());
                }
                if let Some(&strength) = entry.seam_strengths.get(&original_id) {
                    trial.seam_strengths.insert(restored_id.clone(), strength);
                }
                if entry.inactive_seams.contains(&original_id) {
                    trial.inactive_seams.insert(restored_id);
                }
                if trial.compile().is_ok() {
                    template = trial;
                }
            }
            selected = created.first().cloned();
        }
        Command::DeleteArchived { id } => {
            if !template.archive.iter().any(|a| a.id == id) {
                return Err("Archived pieces not found".into());
            }
            template.archive.retain(|a| a.id != id);
        }
        Command::Sew {
            a,
            b,
            reverse,
            ease,
        } => {
            let id = unused_id("seam", template.seams.iter().map(|s| s.id.clone()));
            template.seams.push(SeamSpec {
                a_tail: vec![],
                b_tail: vec![],
                id,
                a,
                b,
                reverse_b: reverse,
                allow_ease: ease,
                notches: vec![],
                stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
            });
        }
        Command::SewMany { seams } => {
            if seams.is_empty() || seams.len() > 256 {
                return Err("Sew 1..256 seams at once".into());
            }
            for (a, b, reverse, ease) in seams {
                let id = unused_id("seam", template.seams.iter().map(|s| s.id.clone()));
                template.seams.push(SeamSpec {
                    a_tail: vec![],
                    b_tail: vec![],
                    id,
                    a,
                    b,
                    reverse_b: reverse,
                    allow_ease: ease,
                    notches: vec![],
                    stiffness: crate::garment::seam::DEFAULT_SEAM_STIFFNESS,
                });
            }
        }
        Command::SewChain {
            seam,
            mut a,
            mut b,
            reverse,
            ease,
        } => {
            if a.is_empty() || b.is_empty() || a.len() > 128 || b.len() > 128 {
                return Err("Choose 1..128 segments on each sewing side".into());
            }
            let old = if let Some(id) = &seam {
                Some(
                    template
                        .seams
                        .iter()
                        .find(|s| &s.id == id)
                        .ok_or("Seam not found")?
                        .clone(),
                )
            } else {
                None
            };
            let id = seam
                .unwrap_or_else(|| unused_id("seam", template.seams.iter().map(|s| s.id.clone())));
            template.seams.retain(|s| s.id != id);
            template.seams.push(SeamSpec {
                id,
                a: a.remove(0),
                b: b.remove(0),
                a_tail: a,
                b_tail: b,
                reverse_b: reverse,
                allow_ease: ease,
                stiffness: old
                    .as_ref()
                    .map_or(crate::garment::seam::DEFAULT_SEAM_STIFFNESS, |s| {
                        s.stiffness
                    }),
                notches: old.map_or_else(Vec::new, |s| s.notches),
            });
        }
        Command::RemoveSeam { seam } => {
            if !template.seams.iter().any(|s| s.id == seam) {
                return Err("Seam not found".into());
            }
            template.seams.retain(|s| s.id != seam);
        }
        Command::SetPanelGrain { panel, degrees } => {
            let index = panel_index(&template, &panel)?;
            if !degrees.is_finite() {
                return Err("A grain angle must be finite".into());
            }
            // Within a half turn either way.
            let degrees = (degrees + 180.).rem_euclid(360.) - 180.;
            let p = &mut template.panels[index];
            if (p.grain_degrees - degrees).abs() < 1e-9 {
                return Err("The grain is there already".into());
            }
            p.grain_degrees = degrees;
            // A quad mesh keeps its grid along the grain.
            if let Some(polygon) = p.polygon.as_mut()
                && let Some(meshing) = polygon.meshing.as_mut()
                && meshing.quads
            {
                meshing.axis_degrees = degrees;
            }
            selected = Some(panel);
        }
        Command::SetPanelCutting { panel, cutting } => {
            let index = panel_index(&template, &panel)?;
            cutting.validate()?;
            let p = &mut template.panels[index];
            if p.cutting == cutting {
                return Err("The cutting data is there already".into());
            }
            p.cutting = cutting;
            selected = Some(panel);
        }
        Command::SetTextureOffset { panel, offset } => {
            panel_index(&template, &panel)?;
            if !offset.is_finite() || offset.length() > 100. {
                return Err("A texture position must be finite and within 100 m".into());
            }
            let before = template
                .texture_offsets
                .get(&panel)
                .copied()
                .unwrap_or_default();
            if before.distance(offset) < 1e-12 {
                return Err("The texture is there already".into());
            }
            if offset.length() < 1e-12 {
                template.texture_offsets.remove(&panel);
            } else {
                template.texture_offsets.insert(panel.clone(), offset);
            }
            selected = Some(panel);
        }
        Command::SetUvLayout { layout, .. } => {
            for (id, placement) in &layout {
                panel_index(&template, id)?;
                placement.validate()?;
            }
            if layout == template.uv_layout {
                return Err("The UV layout is like that already".into());
            }
            template.uv_layout = layout;
        }
        Command::SetMeshRefinement { zones } => {
            if zones.is_empty() {
                return Err("Select the cloth to subdivide first".into());
            }
            let mut changed = 0;
            for (id, wanted) in &zones {
                let index = panel_index(&template, id)?;
                let Some(polygon) = template.panels[index].polygon.as_mut() else {
                    return Err(format!("Piece {id} has no drafted outline to remesh"));
                };
                let mut settings = polygon.meshing_settings();
                if &settings.refine == wanted {
                    continue;
                }
                settings.refine = wanted.clone();
                settings.validate()?;
                polygon.meshing = Some(settings);
                changed += 1;
            }
            if changed == 0 {
                return Err("Those pieces are meshed like that already".into());
            }
            selected = zones.keys().next().cloned();
        }
        Command::SetMeshQuads { panels, quads } => {
            if panels.is_empty() {
                return Err("Select the pieces first".into());
            }
            let mut changed = 0;
            for id in &panels {
                let index = panel_index(&template, id)?;
                let grain = template.panels[index].grain_degrees;
                let Some(polygon) = template.panels[index].polygon.as_mut() else {
                    return Err(format!("Piece {id} has no drafted outline to remesh"));
                };
                let mut settings = polygon.meshing_settings();
                if settings.quads == quads && (!quads || settings.axis_degrees == grain) {
                    continue;
                }
                settings.quads = quads;
                if quads {
                    // The grid runs along the grain.
                    settings.axis_degrees = grain;
                }
                polygon.meshing = Some(settings);
                changed += 1;
            }
            if changed == 0 {
                return Err(if quads {
                    "Those pieces are meshed as quads already".into()
                } else {
                    "Those pieces are meshed as triangles already".into()
                });
            }
            selected = panels.first().cloned();
        }
        Command::SetSeamTears { seam, tears } => {
            if !template.seams.iter().any(|s| s.id == seam) {
                return Err(format!("There is no seam {seam}"));
            }
            let mut merged: Vec<[f64; 2]> = vec![];
            let mut sorted = tears;
            sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
            for [lo, hi] in sorted {
                if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
                    return Err("A tear runs from a start to a later end".into());
                }
                let (lo, hi) = (lo.clamp(0., 1.), hi.clamp(0., 1.));
                match merged.last_mut() {
                    Some(last) if lo <= last[1] => last[1] = last[1].max(hi),
                    _ => merged.push([lo, hi]),
                }
            }
            let before = template.seam_tears.get(&seam).cloned().unwrap_or_default();
            if before == merged {
                return Err("The tears are unchanged".into());
            }
            if merged.is_empty() {
                template.seam_tears.remove(&seam);
            } else {
                template.seam_tears.insert(seam, merged);
            }
        }
        Command::SetSeamStrength { seam, strength } => {
            if !template.seams.iter().any(|s| s.id == seam) {
                return Err(format!("There is no seam {seam}"));
            }
            let before = template.seam_strengths.get(&seam).copied();
            match strength {
                Some(value) => {
                    let range = crate::garment::seam_break::STRENGTH_N_PER_M;
                    if !range.contains(&value) {
                        return Err(format!(
                            "A breaking strength is {} to {} N/m",
                            range.start(),
                            range.end()
                        ));
                    }
                    if before == Some(value) {
                        return Err("The seam has that strength already".into());
                    }
                    template.seam_strengths.insert(seam, value);
                }
                None => {
                    if before.is_none() {
                        return Err("The seam does not break already".into());
                    }
                    template.seam_strengths.remove(&seam);
                }
            }
        }
        Command::BreakStitches { breaks } => {
            if breaks.is_empty() {
                return Err("No stitches broke".into());
            }
            for b in &breaks {
                if !template.seams.iter().any(|s| s.id == b.seam) {
                    return Err(format!("There is no seam {}", b.seam));
                }
                let [lo, hi] = b.span;
                if !(lo.is_finite() && hi.is_finite()) || !(0. ..hi).contains(&lo) || hi > 1. {
                    return Err("A broken stitch lies within its seam".into());
                }
            }
            let tears = crate::garment::seam_break::tears_after(&template.seam_tears, &breaks);
            if tears == template.seam_tears {
                return Err("Those stitches are torn already".into());
            }
            template.seam_tears = tears;
        }
        Command::AddSteam { stamps } => {
            if stamps.is_empty() {
                return Err("No steam to add".into());
            }
            for stamp in &stamps {
                panel_index(&template, &stamp.panel)?;
                stamp.validate()?;
            }
            selected = stamps.first().map(|s| s.panel.clone());
            template.steam.extend(stamps);
        }
        Command::RemoveSteam { panels, eraser } => {
            let before = template.steam.len();
            match &eraser {
                Some((panel, points, radius)) => template.steam.retain(|s| {
                    &s.panel != panel || points.iter().all(|p| s.center.distance(*p) > *radius)
                }),
                None if panels.is_empty() => template.steam.clear(),
                None => template.steam.retain(|s| !panels.contains(&s.panel)),
            }
            if template.steam.len() == before {
                return Err("There is no steam there".into());
            }
        }
        Command::RemoveSeams { seams } => {
            if seams.is_empty() {
                return Err("No seams to delete".into());
            }
            for id in &seams {
                if !template.seams.iter().any(|s| &s.id == id) {
                    return Err(format!("There is no seam {id}"));
                }
            }
            template.seams.retain(|s| !seams.contains(&s.id));
        }
        Command::SetSeamsActive { seams, active } => {
            for id in &seams {
                if !template.seams.iter().any(|s| &s.id == id) {
                    return Err(format!("There is no seam {id}"));
                }
            }
            let mut changed = 0;
            for id in seams {
                changed += usize::from(if active {
                    template.inactive_seams.remove(&id)
                } else {
                    template.inactive_seams.insert(id)
                });
            }
            if changed == 0 {
                return Err(if active {
                    "Those seams are active already".into()
                } else {
                    "Those seams are off already".into()
                });
            }
        }
        Command::SetGraphic { placement } => {
            placement.validate_panel(&template)?;
            selected = Some(placement.panel_id.clone());
            if let Some(existing) = template.graphics.iter_mut().find(|g| g.id == placement.id) {
                if *existing == placement {
                    return Err("Graphic placement is unchanged".into());
                }
                *existing = placement;
            } else {
                template.graphics.push(placement);
            }
        }
        Command::RemoveGraphic { id } => {
            if !template.graphics.iter().any(|g| g.id == id) {
                return Err("Graphic not found".into());
            }
            template.graphics.retain(|g| g.id != id);
        }
        Command::SetTrim { trim } => {
            trim.validate()?;
            if !template.panels.iter().any(|p| p.id == trim.panel_id) {
                return Err("Trim references a missing panel".into());
            }
            selected = Some(trim.panel_id.clone());
            if let Some(existing) = template.trims.iter_mut().find(|t| t.id == trim.id) {
                if *existing == trim {
                    return Err("Trim is unchanged".into());
                }
                *existing = trim;
            } else {
                template.trims.push(trim);
            }
        }
        Command::RemoveTrim { id } => {
            if !template.trims.iter().any(|t| t.id == id) {
                return Err("Trim not found".into());
            }
            template.trims.retain(|t| t.id != id);
        }
        Command::RepeatTrim {
            id,
            copies,
            offset_m,
        } => {
            use crate::garment::trims::TrimKind;
            if !(1..=128).contains(&copies)
                || !offset_m.is_finite()
                || offset_m.length_squared() < 1e-24
                || template.trims.len().saturating_add(copies) > 4096
            {
                return Err(
                    "Repeat requires 1–128 copies, a finite nonzero offset and at most 4096 trims"
                        .into(),
                );
            }
            let original = template
                .trims
                .iter()
                .find(|t| t.id == id)
                .cloned()
                .ok_or("Trim not found")?;
            if template
                .mirror_links
                .iter()
                .any(|link| link.a == original.panel_id || link.b == original.panel_id)
            {
                return Err("Unlink the mirrored panel before repeating trims".into());
            }
            let mut ids: std::collections::HashSet<String> =
                template.trims.iter().map(|t| t.id.clone()).collect();
            let mut next = 1usize;
            let mut additions = Vec::with_capacity(copies);
            for i in 1..=copies {
                let mut copy = original.clone();
                loop {
                    let candidate = format!("trim_{next}");
                    next += 1;
                    if ids.insert(candidate.clone()) {
                        copy.id = candidate;
                        break;
                    }
                }
                let delta = offset_m * i as f64;
                match &mut copy.kind {
                    TrimKind::Button { center_m, .. } | TrimKind::Object { center_m, .. } => {
                        *center_m += delta
                    }
                    TrimKind::Buttonhole { start_m, end_m, .. } => {
                        *start_m += delta;
                        *end_m += delta;
                    }
                    TrimKind::Zipper { path_m, .. }
                    | TrimKind::Topstitch { path_m, .. }
                    | TrimKind::Piping { path_m, .. }
                    | TrimKind::Fray { path_m, .. } => {
                        for point in path_m {
                            *point += delta;
                        }
                    }
                }
                copy.validate()?;
                additions.push(copy);
            }
            selected = Some(original.panel_id);
            template.trims.extend(additions);
        }
    }
    linked::synchronize(source, &mut template)?;
    // Placement coordinates refer to the existing material frame. Topology edits remap
    // them themselves; other edits that change that frame are refused rather than shifting
    // artwork silently. Meshing density and length specifications do not change it.
    let mut checked_graphic_panels = std::collections::BTreeSet::new();
    for graphic in source.graphics.iter().filter(|_| !carries_markings) {
        if !checked_graphic_panels.insert(&graphic.panel_id) {
            continue;
        }
        let old = source
            .panels
            .iter()
            .find(|p| p.id == graphic.panel_id)
            .ok_or("Graphic references a missing panel")?;
        let Some(new) = template.panels.iter().find(|p| p.id == graphic.panel_id) else {
            if deletes_panels {
                continue;
            }
            return Err("Remove graphics before replacing their panel".into());
        };
        if graphic_material_frame(old)? != graphic_material_frame(new)? {
            return Err("Remove graphics before changing their panel's material contour".into());
        }
    }
    let mut checked_trim_panels = std::collections::BTreeSet::new();
    for trim in source.trims.iter().filter(|_| !carries_markings) {
        if !checked_trim_panels.insert(&trim.panel_id) {
            continue;
        }
        let old = source
            .panels
            .iter()
            .find(|p| p.id == trim.panel_id)
            .ok_or("Trim references a missing panel")?;
        let Some(new) = template.panels.iter().find(|p| p.id == trim.panel_id) else {
            if deletes_panels {
                continue;
            }
            return Err("Remove trims before replacing their panel".into());
        };
        if mirrored_trim_panel.as_ref() != Some(&trim.panel_id)
            && graphic_material_frame(old)? != graphic_material_frame(new)?
        {
            return Err("Remove trims before changing their panel's material contour".into());
        }
    }
    template
        .graphics
        .retain(|g| template.panels.iter().any(|p| p.id == g.panel_id));
    template
        .trims
        .retain(|t| template.panels.iter().any(|p| p.id == t.panel_id));
    template
        .pin_targets
        .retain(|target| template.panels.iter().any(|p| p.id == target.panel));
    template
        .frozen_panels
        .retain(|target| template.panels.iter().any(|p| p.id == target.panel));
    template
        .panel_wraps
        .retain(|id, _| template.panels.iter().any(|p| &p.id == id));
    template
        .locked_panels
        .retain(|id| template.panels.iter().any(|p| &p.id == id));
    prune_simulation_settings(&mut template);
    let garment = template.compile()?;
    let dropped_archived_seams =
        count_dropped_archived_seams_with_mode(source, &template, archived_seam_mode);
    Ok(Edit {
        reset_simulation: !same_physics(source, &template),
        template,
        garment,
        selected,
        new_point,
        dropped_archived_seams,
    })
}

/// Shared boundary-splitting implementation for [`Command::SplitBoundary`] and atomic
/// [`Command::CutAndExtend`]. When `extend_line` is `Some((line, at_start, pre_split_extended_end))`,
/// enforces the `<= 2 * FLATNESS_M` proximity bound before `normalize`, reads `polygon.points[new_index]`
/// *after* `normalize`, and snaps the extended internal-line endpoint bit-for-bit to it.
fn apply_split_boundary(
    source: &GarmentTemplate,
    template: &mut GarmentTemplate,
    panel: &str,
    edge: &str,
    at_m: f64,
    extend_line: Option<(&str, bool, DVec2)>,
) -> Result<usize, String> {
    if !at_m.is_finite() || at_m <= 0. {
        return Err("Insert position must be a positive finite length".into());
    }
    let sewn = seam_uses(template, panel, edge);
    // The split re-anchors the outline: fix every board origin first, so a piece laid
    // out automatically does not jump to the board's origin.
    freeze_layouts(template);
    let p = template
        .panels
        .iter_mut()
        .find(|p| p.id == panel)
        .ok_or("Panel not found")?;
    let before = p
        .polygon
        .clone()
        .ok_or("This panel has no editable contour")?;
    let split_curve_att = if before.curves.contains_key(edge) {
        shapes::capture_edge_attachments(&before, |e| e == edge, false)?
    } else {
        Vec::new()
    };
    let (new_index, name, current, left_len, right_len, parameter, curved, moved_notches) = {
        let polygon = p
            .polygon
            .as_mut()
            .ok_or("This panel has no editable contour")?;
        let index = polygon
            .edges
            .iter()
            .position(|name| name == edge)
            .ok_or("Boundary not found")?;
        let current = edge_length(polygon, edge)?;
        if at_m >= current {
            return Err("Insert position is beyond the boundary".into());
        }
        if polygon.notches.get(edge).is_some_and(|notches| {
            notches
                .iter()
                .any(|notch| (notch.at * current - at_m).abs() < markings::end_clearance(notch))
        }) {
            return Err(
                "Split would place a notch within 1 mm of a boundary end or inside its V span; move or remove it first"
                    .into(),
            );
        }
        let count = polygon.points.len();
        let a = polygon.points[index];
        let b = polygon.points[(index + 1) % count];
        let controls = polygon.curves.get(edge).copied();
        let (point, first, second, parameter) = match controls {
            // Any cubic parameter splits the outline exactly; the point
            // is placed at the requested material arclength.
            Some([c1, c2]) => {
                let cubic = [a, c1, c2, b];
                let parameter = parameter_at_arclength(cubic, at_m)?;
                let (mut left, mut right) = split_cubic(cubic, parameter);
                // The halves are flattened separately, which moves their sampled
                // length by up to some hundredths of a millimetre. On a sewn curve,
                // nudge one half's outer handle (the joint keeps its tangent) until
                // both add up to the sewn length again.
                if sewn {
                    (left, right) = sewn_edit::match_split_length(left, right, current)
                        .ok_or(
                            "This curve cannot be split there without changing its sewn length; split it a little further along",
                        )?;
                }
                (left[3], [left[1], left[2]], [right[1], right[2]], parameter)
            }
            None => {
                let t = at_m / current;
                (a.lerp(b, t), [DVec2::ZERO; 2], [DVec2::ZERO; 2], t)
            }
        };
        let new_index = index + 1;
        polygon.points.insert(new_index, point);
        if let Some((_, _, pre_split_extended_end)) = extend_line
            && polygon.points[new_index].distance(pre_split_extended_end)
                > 2.0 * crate::garment::curves::FLATNESS_M
        {
            return Err("The split point does not match where the line reaches the outline".into());
        }
        let name = split_edge_name(&polygon.edges, edge);
        polygon.edges.insert(new_index, name.clone());
        if controls.is_some() {
            polygon.curves.insert(edge.to_string(), first);
            polygon.curves.insert(name.clone(), second);
        }
        // Carry draft markings across the split. The two halves are the
        // same physical boundary, so the allowance applies to both, and
        // each notch keeps its material arclength position.
        if let Some(width) = polygon.seam_allowances.get(edge).copied() {
            polygon.seam_allowances.insert(name.clone(), width);
        }
        // The halves' actual sampled lengths, not the requested split length, so a
        // curved-edge notch keeps its material arclength position.
        let left_len = edge_length(polygon, edge)?;
        let right_len = edge_length(polygon, &name)?;
        let mut moved_notches = vec![];
        if let Some(notches) = polygon.notches.remove(edge) {
            let (mut left, mut right) = (Vec::new(), Vec::new());
            for mut notch in notches {
                let old = notch.at;
                let along = notch.at * current;
                if along < left_len {
                    notch.at = along / left_len;
                    moved_notches.push((old, edge.to_string(), notch.at));
                    left.push(notch);
                } else {
                    notch.at = (along - left_len) / right_len;
                    moved_notches.push((old, name.clone(), notch.at));
                    right.push(notch);
                }
            }
            for (target, list) in [(edge.to_string(), left), (name.clone(), right)] {
                if !list.is_empty() {
                    polygon.notches.insert(target, list);
                }
            }
        }
        // A required length of the whole boundary is shared between the halves in
        // proportion to their lengths: their sum is the same specification.
        if let Some(target) = polygon.target_lengths.remove(edge) {
            let whole = left_len + right_len;
            polygon
                .target_lengths
                .insert(edge.to_string(), target * left_len / whole);
            polygon
                .target_lengths
                .insert(name.clone(), target * right_len / whole);
        }
        (
            new_index,
            name,
            current,
            left_len,
            right_len,
            parameter,
            controls.is_some(),
            moved_notches,
        )
    };
    normalize(p);
    let mut extended_skip: Option<(&str, usize)> = None;
    if let Some((line, at_start, _)) = extend_line {
        let polygon = p
            .polygon
            .as_mut()
            .ok_or("This panel has no editable contour")?;
        let p_split = polygon.points[new_index];
        let l = polygon
            .lines
            .iter_mut()
            .find(|l| l.id == line)
            .ok_or("Internal line not found")?;
        let k = if at_start { 0 } else { l.points.len() - 1 };
        l.points[k] = p_split;
        l.samples()?;
        extended_skip = Some((line, k));
    }
    if !split_curve_att.is_empty()
        && let Some(polygon) = p.polygon.as_mut()
    {
        let total = left_len + right_len;
        reattach_edited_edges_with_map(
            polygon,
            &split_curve_att,
            |_, frac| {
                let along = (frac * total).clamp(0.0, total);
                if along <= left_len {
                    let f = if left_len > 0.0 {
                        (along / left_len).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    Some((edge.to_string(), f))
                } else {
                    let f = if right_len > 0.0 {
                        ((along - left_len) / right_len).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    Some((name.clone(), f))
                }
            },
            |lid, pi| extended_skip == Some((lid, pi)),
        )?;
    }
    if sewn {
        // Each seam on the boundary sews the same material, now on two boundaries.
        let f = left_len / current;
        let pieces = [
            Piece::to([0., f], edge, [0., 1.]),
            Piece::to([f, 1.], &name, [0., 1.]),
        ];
        let done = rewrite::remap_boundary(
            &mut template.seams,
            panel,
            edge,
            &pieces,
            &|r| sewn_edit::ref_length(source, r),
            &sewn_edit::part_id,
        )?;
        sewn_edit::carry_seam_data(template, &done)?;
    }
    prune_archived_boundaries(template, panel, &[edge.to_string()]);
    if let Some(grading) = template.grading.as_mut() {
        apply_grading::rules_after_split(grading, panel, &before, edge, &name, parameter, curved)?;
        apply_grading::remap_notch_rules(grading, panel, |e, at| {
            moved_notch(&moved_notches, edge, e, at).or_else(|| {
                (e == edge).then(|| {
                    let along = at * current;
                    if along < left_len {
                        (edge.to_string(), along / left_len)
                    } else {
                        (name.clone(), (along - left_len) / right_len)
                    }
                })
            })
        });
    }
    // Carry elastic/tape/puckering springs (and any matching line folds) onto the second half
    // of the split boundary so neither SplitBoundary nor CutAndExtend drops half the setting.
    let copied_springs: Vec<_> = template
        .line_springs
        .iter()
        .filter(|s| s.panel == panel && s.line == edge)
        .map(|s| {
            let mut copy = s.clone();
            copy.line = name.clone();
            copy
        })
        .collect();
    template.line_springs.extend(copied_springs);
    let copied_folds: Vec<_> = template
        .line_folds
        .iter()
        .filter(|f| f.panel == panel && f.line == edge)
        .map(|f| {
            let mut copy = f.clone();
            copy.line = name.clone();
            copy
        })
        .collect();
    template.line_folds.extend(copied_folds);
    sewn_edit::split_measurements(template, panel, edge, &name);
    Ok(new_index)
}

/// Rigid rotation around a material-space pivot. Rest UV and area never change.
pub fn rotate_about(placement: &Placement, pivot: DVec3, axis: DVec3, angle: f64) -> Placement {
    let r = placement.rotation_degrees * std::f64::consts::PI / 180.;
    let old = DQuat::from_euler(EulerRot::XYZ, r.x, r.y, r.z);
    let new = DQuat::from_axis_angle(axis, angle) * old;
    let (x, y, z) = new.to_euler(EulerRot::XYZ);
    Placement {
        translation: placement.transform(pivot) - new * pivot,
        rotation_degrees: DVec3::new(x, y, z) * 180. / std::f64::consts::PI,
    }
}

/// Compose a world-space rigid motion with a panel arrangement. The quaternion
/// must be unit length; invalid transforms fail rather than scaling cloth.
pub fn transform_placement(
    placement: &Placement,
    pivot: DVec3,
    translation: DVec3,
    rotation: DQuat,
) -> Result<Placement, String> {
    if !pivot.is_finite()
        || !translation.is_finite()
        || !rotation.is_finite()
        || (rotation.length_squared() - 1.).abs() > 1e-10
        || !placement.translation.is_finite()
        || !placement.rotation_degrees.is_finite()
    {
        return Err("Group placement requires a finite rigid transform".into());
    }
    if rotation == DQuat::IDENTITY || rotation == -DQuat::IDENTITY {
        let next = placement.translation + translation;
        if !next.is_finite() {
            return Err("Group placement exceeds finite coordinates".into());
        }
        return Ok(Placement {
            translation: next,
            ..placement.clone()
        });
    }
    let rotation = rotation.normalize();
    let r = placement.rotation_degrees * (std::f64::consts::PI / 180.);
    let orientation = rotation * DQuat::from_euler(EulerRot::XYZ, r.x, r.y, r.z);
    let (x, y, z) = orientation.to_euler(EulerRot::XYZ);
    let result = Placement {
        translation: pivot + rotation * (placement.translation - pivot) + translation,
        rotation_degrees: DVec3::new(x, y, z) * (180. / std::f64::consts::PI),
    };
    if !result.translation.is_finite() || !result.rotation_degrees.is_finite() {
        return Err("Group placement exceeds finite coordinates".into());
    }
    Ok(result)
}

/// History stores editable templates, never GPU resources or transient indices. Each entry
/// keeps the name of the edit it undoes, so the steps can be listed and jumped to.
#[derive(Default)]
pub struct History {
    /// Templates before each edit, oldest first, with the edit's name.
    undo: Vec<(GarmentTemplate, String)>,
    /// Templates after each undone edit, the next one to redo last, with the edit's name.
    redo: Vec<(GarmentTemplate, String)>,
}

/// Edits kept for undo.
pub const HISTORY_STEPS: usize = 32;

impl History {
    pub fn record(&mut self, old: GarmentTemplate) {
        self.record_named(old, "Edit");
    }
    /// Remember `old`, the template before an edit called `name`.
    pub fn record_named(&mut self, old: GarmentTemplate, name: impl Into<String>) {
        if self.undo.len() == HISTORY_STEPS {
            self.undo.remove(0);
        }
        self.undo.push((old, name.into()));
        self.redo.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Names of the edits that can be undone, oldest first.
    pub fn done(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().map(|(_, name)| name.as_str())
    }
    /// Names of the edits that can be redone, the next one first.
    pub fn undone(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|(_, name)| name.as_str())
    }
    pub fn restore(&mut self, current: &GarmentTemplate, redo: bool) -> Result<Edit, String> {
        self.restore_checked(current, redo, |_| Ok(()))
    }
    /// Validate the complete candidate before consuming either history stack.
    /// Native callers can reject physically invalid restored targets atomically.
    pub fn restore_checked(
        &mut self,
        current: &GarmentTemplate,
        redo: bool,
        validate: impl FnOnce(&Edit) -> Result<(), String>,
    ) -> Result<Edit, String> {
        self.restore_steps_checked(current, redo, 1, validate)
    }
    /// Undo (or redo) `steps` edits at once: only the template reached is compiled and
    /// validated, and nothing moves between the stacks unless it is accepted.
    pub fn restore_steps_checked(
        &mut self,
        current: &GarmentTemplate,
        redo: bool,
        steps: usize,
        validate: impl FnOnce(&Edit) -> Result<(), String>,
    ) -> Result<Edit, String> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if from.is_empty() {
            return Err("History is empty".into());
        }
        if steps == 0 || steps > from.len() {
            return Err("History has no such step".into());
        }
        // The size on show is a view, not an edit: undo keeps it.
        let mut template = from[from.len() - steps].0.clone();
        crate::garment::grading::apply::keep_shown_sizes(current, &mut template);
        let garment = template.compile()?;
        let edit = Edit {
            reset_simulation: !same_physics(current, &template),
            template,
            garment,
            selected: None,
            new_point: None,
            dropped_archived_seams: 0,
        };
        validate(&edit)?;
        let mut carried = current.clone();
        for _ in 0..steps {
            let (template, name) = from.pop().expect("checked above");
            to.push((carried, name));
            carried = template;
        }
        Ok(edit)
    }
}

/// Pure, read-only 2D seam walking geometry: anchors side A stationary on the
/// board and rolls a ghost copy of side B's panel along side A by arclength `s`,
/// aligning position, tangent, and outward normal while handling `reverse_b` and
/// M:N seam chains faithfully.
pub mod seam_walk {
    use super::{Command, layout, rotate_2d};
    use crate::garment::{
        GarmentTemplate,
        markings::{self, Notch, NotchKind},
        seam::{BoundaryRef, Side},
        template::Panel,
    };
    use glam::DVec2;

    /// One directed segment of a walked seam side in its panel's local material coordinates.
    #[derive(Clone, Debug)]
    pub struct WalkSegment {
        pub panel_id: String,
        pub edge_name: Option<String>,
        pub range: [f64; 2],
        pub effectively_reversed: bool,
        pub points_local: Vec<DVec2>,
        pub seg_start_s: f64,
        pub seg_length: f64,
        pub full_boundary_length: f64,
        pub outward_sign: f64,
    }

    /// A notch (draft notch or seam correspondence knot) mapped onto a walked chain.
    #[derive(Clone, Debug)]
    pub struct WalkNotch {
        pub panel_id: String,
        pub chain_s_m: f64,
        pub position_local: DVec2,
        pub outward_local: DVec2,
        pub length_m: f64,
        pub kind: NotchKind,
        pub is_seam_knot: bool,
    }

    /// One complete side (A or B) of a walked seam.
    #[derive(Clone, Debug)]
    pub struct WalkChain {
        pub segments: Vec<WalkSegment>,
        pub total_length_m: f64,
        pub notches: Vec<WalkNotch>,
    }

    /// One knot-to-knot interval along the walked seam, matching `seam::audit::Interval`.
    #[derive(Clone, Debug, PartialEq)]
    pub struct WalkInterval {
        pub a: [f64; 2],
        pub b: [f64; 2],
        pub a_length_m: f64,
        pub b_length_m: f64,
        /// `b_length_m - a_length_m`: positive means B has more material.
        pub difference_m: f64,
        /// Cumulative `B - A` from the start of the seam through the end of this interval.
        pub cumulative_difference_m: f64,
    }

    /// Evaluated frame on a walked chain at one arclength.
    #[derive(Clone, Copy, Debug)]
    pub struct ChainSample {
        pub segment_index: usize,
        pub position_local: DVec2,
        pub tangent_local: DVec2,
        pub outward_local: DVec2,
        /// Normalized arclength in `[0, 1]` on the underlying directed boundary.
        pub boundary_t: f64,
    }

    /// Rigid/reflected 2D isometry mapping panel B's local material coordinates onto
    /// the 2D board so side B meets stationary side A at `(pos_a_board, tangent_a_board)`
    /// with outward normals opposing (`map_dir(normal_b_local) == -normal_a_board`).
    #[derive(Clone, Copy, Debug)]
    pub struct GhostTransform {
        pub pos_a_board: DVec2,
        pub tangent_a_board: DVec2,
        pub normal_a_board: DVec2,
        pub pos_b_local: DVec2,
        pub tangent_b_local: DVec2,
        pub normal_b_local: DVec2,
    }

    impl GhostTransform {
        pub fn map_point(&self, q_local: DVec2) -> DVec2 {
            let d = q_local - self.pos_b_local;
            self.pos_a_board + self.tangent_a_board * d.dot(self.tangent_b_local)
                - self.normal_a_board * d.dot(self.normal_b_local)
        }

        pub fn map_dir(&self, v_local: DVec2) -> DVec2 {
            self.tangent_a_board * v_local.dot(self.tangent_b_local)
                - self.normal_a_board * v_local.dot(self.normal_b_local)
        }
    }

    /// One notch rendered on the 2D board: base, outward tip, arclength, shape and knot flag.
    #[derive(Clone, Copy, Debug)]
    pub struct BoardNotch {
        pub base: DVec2,
        pub tip: DVec2,
        pub chain_s_m: f64,
        pub kind: NotchKind,
        pub is_seam_knot: bool,
    }

    /// Complete read-only evaluation of a seam walk at arclength `walked_m`.
    #[derive(Clone, Debug)]
    pub struct WalkReadout {
        pub seam_id: String,
        pub walked_m: f64,
        pub max_walk_m: f64,
        pub length_a_m: f64,
        pub length_b_m: f64,
        pub remaining_a_m: f64,
        pub remaining_b_m: f64,
        /// `length_b_m - length_a_m`, matching `seam::audit::SeamAudit::difference_m`.
        pub difference_m: f64,
        pub contact_a_board: DVec2,
        pub tangent_a_board: DVec2,
        pub normal_a_board: DVec2,
        pub panel_a_id: String,
        pub edge_a: Option<String>,
        pub boundary_t_a: f64,
        pub panel_b_id: String,
        pub edge_b: Option<String>,
        pub boundary_t_b: f64,
        pub transform_b: GhostTransform,
        pub ghost_outline_board: Vec<DVec2>,
        pub ghost_seam_b_board: Vec<Vec<DVec2>>,
        pub seam_a_board: Vec<Vec<DVec2>>,
        pub notches_a_board: Vec<BoardNotch>,
        pub notches_b_board: Vec<BoardNotch>,
    }

    /// Prebuilt read-only seam-walk session for one seam in a `GarmentTemplate`.
    #[derive(Clone, Debug)]
    pub struct SeamWalk {
        pub seam_id: String,
        pub chain_a: WalkChain,
        pub chain_b: WalkChain,
        pub seam_notches: Vec<[f64; 2]>,
    }

    fn rectangle_side_points(panel: &Panel, side: Side) -> Vec<DVec2> {
        let (w, h) = (panel.pattern.width, panel.pattern.height);
        match side {
            Side::Top => vec![DVec2::ZERO, DVec2::new(w, 0.)],
            Side::Right => vec![DVec2::new(w, 0.), DVec2::new(w, h)],
            Side::Bottom => vec![DVec2::new(w, h), DVec2::new(0., h)],
            Side::Left => vec![DVec2::new(0., h), DVec2::ZERO],
        }
    }

    fn panel_outline_local(panel: &Panel) -> Vec<DVec2> {
        if let Some(poly) = &panel.polygon
            && let Ok(outer) = poly.outer_points()
        {
            return outer;
        }
        let (w, h) = (panel.pattern.width, panel.pattern.height);
        vec![
            DVec2::ZERO,
            DVec2::new(w, 0.),
            DVec2::new(w, h),
            DVec2::new(0., h),
        ]
    }

    fn boundary_polyline(panel: &Panel, r: &BoundaryRef) -> Result<Vec<DVec2>, String> {
        if let Some(edge) = &r.edge {
            let poly = panel
                .polygon
                .as_ref()
                .ok_or_else(|| format!("Panel {} has no polygon", panel.id))?;
            poly.named_boundary(edge)
                .ok_or_else(|| format!("Unknown boundary {edge} on {}", panel.id))
        } else {
            if panel.polygon.is_some() {
                return Err(format!(
                    "Polygon seam on {} requires a named edge",
                    panel.id
                ));
            }
            Ok(rectangle_side_points(panel, r.side))
        }
    }

    fn trim_polyline(points: &[DVec2], range: [f64; 2]) -> Result<(Vec<DVec2>, f64), String> {
        if points.len() < 2
            || !range.iter().all(|v| v.is_finite())
            || range[0] < 0.
            || range[1] > 1.
            || range[1] - range[0] < 1e-9
        {
            return Err("Invalid seam boundary range".into());
        }
        let mut cum = Vec::with_capacity(points.len());
        cum.push(0.0);
        for w in points.windows(2) {
            cum.push(cum.last().copied().unwrap_or(0.) + w[0].distance(w[1]));
        }
        let total = *cum.last().unwrap_or(&0.);
        if total <= 1e-12 || !total.is_finite() {
            return Err("Zero-length seam boundary".into());
        }
        let s0 = range[0] * total;
        let s1 = range[1] * total;
        let eval = |target: f64| -> DVec2 {
            let idx = cum
                .partition_point(|&c| c <= target)
                .saturating_sub(1)
                .min(points.len() - 2);
            let span = cum[idx + 1] - cum[idx];
            let frac = if span > 1e-15 {
                ((target - cum[idx]) / span).clamp(0., 1.)
            } else {
                0.
            };
            points[idx].lerp(points[idx + 1], frac)
        };
        let mut out = Vec::with_capacity(points.len() + 2);
        out.push(eval(s0));
        for k in 1..points.len() - 1 {
            if cum[k] > s0 + 1e-12 && cum[k] < s1 - 1e-12 {
                out.push(points[k]);
            }
        }
        out.push(eval(s1));
        Ok((out, total))
    }

    fn sample_polyline(points: &[DVec2], distance_m: f64) -> (DVec2, DVec2) {
        let mut consumed = 0.0;
        let mut last_dir = DVec2::X;
        for w in points.windows(2) {
            let seg = w[1] - w[0];
            let len = seg.length();
            if len <= 1e-15 {
                continue;
            }
            let dir = seg / len;
            last_dir = dir;
            if consumed + len >= distance_m - 1e-12 {
                let frac = ((distance_m - consumed) / len).clamp(0., 1.);
                return (w[0] + seg * frac, dir);
            }
            consumed += len;
        }
        (points.last().copied().unwrap_or(DVec2::ZERO), last_dir)
    }

    fn panel_to_board(template: &GarmentTemplate, panel_id: &str, p_local: DVec2) -> DVec2 {
        let Some(index) = template.panels.iter().position(|p| p.id == panel_id) else {
            return p_local;
        };
        layout(template, index) + rotate_2d(p_local, template.panels[index].layout_rotation_degrees)
    }

    fn panel_dir_to_board(template: &GarmentTemplate, panel_id: &str, dir_local: DVec2) -> DVec2 {
        let Some(index) = template.panels.iter().position(|p| p.id == panel_id) else {
            return dir_local;
        };
        rotate_2d(dir_local, template.panels[index].layout_rotation_degrees).normalize_or_zero()
    }

    impl WalkChain {
        pub fn sample(&self, s_m: f64) -> ChainSample {
            let s = s_m.clamp(0., self.total_length_m);
            let mut seg_idx = self.segments.len().saturating_sub(1);
            for (i, seg) in self.segments.iter().enumerate() {
                if s <= seg.seg_start_s + seg.seg_length + 1e-12 || i + 1 == self.segments.len() {
                    seg_idx = i;
                    break;
                }
            }
            let seg = &self.segments[seg_idx];
            let local_s = (s - seg.seg_start_s).clamp(0., seg.seg_length);
            let (pos, tangent) = sample_polyline(&seg.points_local, local_s);
            let outward =
                (DVec2::new(tangent.y, -tangent.x) * seg.outward_sign).normalize_or_zero();
            let u_dir = if seg.seg_length > 1e-15 {
                (local_s / seg.seg_length).clamp(0., 1.)
            } else {
                0.
            };
            let u_orig = if seg.effectively_reversed {
                1. - u_dir
            } else {
                u_dir
            };
            let boundary_t = seg.range[0] + u_orig * (seg.range[1] - seg.range[0]);
            ChainSample {
                segment_index: seg_idx,
                position_local: pos,
                tangent_local: tangent,
                outward_local: outward,
                boundary_t,
            }
        }
    }

    fn build_chain(
        template: &GarmentTemplate,
        refs: Vec<&BoundaryRef>,
        reverse_chain: bool,
        seam_knot_ts: &[f64],
    ) -> Result<WalkChain, String> {
        if refs.is_empty() {
            return Err("Seam side has no segments".into());
        }
        let mut raw: Vec<(&BoundaryRef, bool)> = refs
            .into_iter()
            .map(|r| (r, r.reversed ^ reverse_chain))
            .collect();
        if reverse_chain {
            raw.reverse();
        }
        let mut segments = Vec::with_capacity(raw.len());
        let mut total_length_m = 0.0;
        for (r, eff_rev) in raw {
            let panel = template
                .panels
                .iter()
                .find(|p| p.id == r.panel)
                .ok_or_else(|| format!("Missing seam panel {}", r.panel))?;
            let full = boundary_polyline(panel, r)?;
            let (mut trimmed, full_len) = trim_polyline(&full, r.range)?;
            if eff_rev {
                trimmed.reverse();
            }
            let seg_len = markings::polyline_length(&trimmed);
            if seg_len <= 1e-12 {
                return Err(format!("Zero-length seam segment on {}", r.panel));
            }
            segments.push(WalkSegment {
                panel_id: r.panel.clone(),
                edge_name: r.edge.clone(),
                range: r.range,
                effectively_reversed: eff_rev,
                points_local: trimmed,
                seg_start_s: total_length_m,
                seg_length: seg_len,
                full_boundary_length: full_len,
                outward_sign: if eff_rev { -1. } else { 1. },
            });
            total_length_m += seg_len;
        }
        let mut notches = Vec::new();
        // Draft notches from each segment's polygon boundary.
        for seg in &segments {
            let Some(edge) = &seg.edge_name else {
                continue;
            };
            let Some(panel) = template.panels.iter().find(|p| p.id == seg.panel_id) else {
                continue;
            };
            let Some(poly) = &panel.polygon else {
                continue;
            };
            let Some(list) = poly.notches.get(edge) else {
                continue;
            };
            let span = seg.range[1] - seg.range[0];
            for notch in list {
                if notch.at < seg.range[0] - 1e-12 || notch.at > seg.range[1] + 1e-12 {
                    continue;
                }
                let u = ((notch.at - seg.range[0]) / span).clamp(0., 1.);
                let u_dir = if seg.effectively_reversed { 1. - u } else { u };
                let local_s = u_dir * seg.seg_length;
                let (pos, tangent) = sample_polyline(&seg.points_local, local_s);
                let outward =
                    (DVec2::new(tangent.y, -tangent.x) * seg.outward_sign).normalize_or_zero();
                notches.push(WalkNotch {
                    panel_id: seg.panel_id.clone(),
                    chain_s_m: seg.seg_start_s + local_s,
                    position_local: pos,
                    outward_local: outward,
                    length_m: notch.length_m,
                    kind: notch.kind,
                    is_seam_knot: false,
                });
            }
        }
        let mut chain = WalkChain {
            segments,
            total_length_m,
            notches,
        };
        // Seam correspondence knots (`seam.notches`).
        for &t in seam_knot_ts {
            let s = t.clamp(0., 1.) * chain.total_length_m;
            let sample = chain.sample(s);
            let panel_id = chain.segments[sample.segment_index].panel_id.clone();
            chain.notches.push(WalkNotch {
                panel_id,
                chain_s_m: s,
                position_local: sample.position_local,
                outward_local: sample.outward_local,
                length_m: 0.006,
                kind: NotchKind::Slit,
                is_seam_knot: true,
            });
        }
        chain
            .notches
            .sort_by(|x, y| x.chain_s_m.total_cmp(&y.chain_s_m));
        Ok(chain)
    }

    impl SeamWalk {
        /// Build a read-only seam-walk session for `seam_id` without mutating `template`.
        pub fn new(template: &GarmentTemplate, seam_id: &str) -> Result<Self, String> {
            let seam = template
                .seams
                .iter()
                .find(|s| s.id == seam_id)
                .ok_or_else(|| format!("Seam {seam_id} not found"))?;
            let a_knots: Vec<f64> = seam.notches.iter().map(|n| n[0]).collect();
            let b_knots: Vec<f64> = seam.notches.iter().map(|n| n[1]).collect();
            let chain_a = build_chain(template, seam.side(false).collect(), false, &a_knots)?;
            let chain_b = build_chain(
                template,
                seam.side(true).collect(),
                seam.reverse_b,
                &b_knots,
            )?;
            Ok(Self {
                seam_id: seam.id.clone(),
                chain_a,
                chain_b,
                seam_notches: seam.notches.clone(),
            })
        }

        /// Knot-to-knot interval lengths and differences, matching `seam::audit::report`.
        pub fn intervals(&self) -> Vec<WalkInterval> {
            let knots: Vec<[f64; 2]> = std::iter::once([0., 0.])
                .chain(self.seam_notches.iter().copied())
                .chain(std::iter::once([1., 1.]))
                .collect();
            let mut out = Vec::with_capacity(knots.len().saturating_sub(1));
            let mut cumulative = 0.0;
            for k in knots.windows(2) {
                let a_length_m = self.chain_a.total_length_m * (k[1][0] - k[0][0]);
                let b_length_m = self.chain_b.total_length_m * (k[1][1] - k[0][1]);
                let difference_m = b_length_m - a_length_m;
                cumulative += difference_m;
                out.push(WalkInterval {
                    a: [k[0][0], k[1][0]],
                    b: [k[0][1], k[1][1]],
                    a_length_m,
                    b_length_m,
                    difference_m,
                    cumulative_difference_m: cumulative,
                });
            }
            out
        }

        /// Maximum 1:1 walked arclength along both sides (`min(len_a, len_b)`).
        pub fn max_walk_m(&self) -> f64 {
            self.chain_a.total_length_m.min(self.chain_b.total_length_m)
        }

        /// Project a board-space pointer point onto stationary side A's seam curve,
        /// returning `(walked_m, distance_m)`.
        pub fn project_board_point(
            &self,
            template: &GarmentTemplate,
            board_pt: DVec2,
        ) -> (f64, f64) {
            let mut best_dist = f64::INFINITY;
            let mut best_s = 0.0;
            for seg in &self.chain_a.segments {
                let mut consumed = 0.0;
                for w in seg.points_local.windows(2) {
                    let a = panel_to_board(template, &seg.panel_id, w[0]);
                    let b = panel_to_board(template, &seg.panel_id, w[1]);
                    let d = b - a;
                    let len = d.length();
                    if len <= 1e-15 {
                        continue;
                    }
                    let t = ((board_pt - a).dot(d) / (len * len)).clamp(0., 1.);
                    let proj = a + d * t;
                    let dist = board_pt.distance(proj);
                    if dist < best_dist {
                        best_dist = dist;
                        best_s = seg.seg_start_s + consumed + t * len;
                    }
                    consumed += len;
                }
            }
            (best_s.clamp(0., self.max_walk_m()), best_dist)
        }

        /// Evaluate the ghost transform, transformed outline, notches, and HUD numbers
        /// at walked arclength `walked_m` (clamped to `[0, max_walk_m]`).
        pub fn walk(&self, template: &GarmentTemplate, walked_m: f64) -> WalkReadout {
            let max_walk = self.max_walk_m();
            let s = walked_m.clamp(0., max_walk);
            let sa = self.chain_a.sample(s);
            let sb = self.chain_b.sample(s);
            let seg_a = &self.chain_a.segments[sa.segment_index];
            let seg_b = &self.chain_b.segments[sb.segment_index];
            let pos_a_board = panel_to_board(template, &seg_a.panel_id, sa.position_local);
            let tangent_a_board = panel_dir_to_board(template, &seg_a.panel_id, sa.tangent_local);
            let normal_a_board = panel_dir_to_board(template, &seg_a.panel_id, sa.outward_local);
            let transform_b = GhostTransform {
                pos_a_board,
                tangent_a_board,
                normal_a_board,
                pos_b_local: sb.position_local,
                tangent_b_local: sb.tangent_local,
                normal_b_local: sb.outward_local,
            };
            let ghost_outline_board = template
                .panels
                .iter()
                .find(|p| p.id == seg_b.panel_id)
                .map(|panel| {
                    panel_outline_local(panel)
                        .into_iter()
                        .map(|p| transform_b.map_point(p))
                        .collect()
                })
                .unwrap_or_default();
            let seam_a_board: Vec<Vec<DVec2>> = self
                .chain_a
                .segments
                .iter()
                .map(|seg| {
                    seg.points_local
                        .iter()
                        .map(|p| panel_to_board(template, &seg.panel_id, *p))
                        .collect()
                })
                .collect();
            let ghost_seam_b_board: Vec<Vec<DVec2>> = self
                .chain_b
                .segments
                .iter()
                .filter(|seg| seg.panel_id == seg_b.panel_id)
                .map(|seg| {
                    seg.points_local
                        .iter()
                        .map(|p| transform_b.map_point(*p))
                        .collect()
                })
                .collect();
            let notches_a_board: Vec<BoardNotch> = self
                .chain_a
                .notches
                .iter()
                .map(|n| {
                    let base = panel_to_board(template, &n.panel_id, n.position_local);
                    let dir = panel_dir_to_board(template, &n.panel_id, n.outward_local);
                    BoardNotch {
                        base,
                        tip: base + dir * n.length_m,
                        chain_s_m: n.chain_s_m,
                        kind: n.kind,
                        is_seam_knot: n.is_seam_knot,
                    }
                })
                .collect();
            let notches_b_board: Vec<BoardNotch> = self
                .chain_b
                .notches
                .iter()
                .filter(|n| n.panel_id == seg_b.panel_id)
                .map(|n| {
                    let base = transform_b.map_point(n.position_local);
                    let dir = transform_b.map_dir(n.outward_local);
                    BoardNotch {
                        base,
                        tip: base + dir * n.length_m,
                        chain_s_m: n.chain_s_m,
                        kind: n.kind,
                        is_seam_knot: n.is_seam_knot,
                    }
                })
                .collect();
            let len_a = self.chain_a.total_length_m;
            let len_b = self.chain_b.total_length_m;
            WalkReadout {
                seam_id: self.seam_id.clone(),
                walked_m: s,
                max_walk_m: max_walk,
                length_a_m: len_a,
                length_b_m: len_b,
                remaining_a_m: (len_a - s).max(0.),
                remaining_b_m: (len_b - s).max(0.),
                difference_m: len_b - len_a,
                contact_a_board: pos_a_board,
                tangent_a_board,
                normal_a_board,
                panel_a_id: seg_a.panel_id.clone(),
                edge_a: seg_a.edge_name.clone(),
                boundary_t_a: sa.boundary_t,
                panel_b_id: seg_b.panel_id.clone(),
                edge_b: seg_b.edge_name.clone(),
                boundary_t_b: sb.boundary_t,
                transform_b,
                ghost_outline_board,
                ghost_seam_b_board,
                seam_a_board,
                notches_a_board,
                notches_b_board,
            }
        }

        /// Build a single undoable `Command::SetNotchPair` placing matched notches at
        /// arclength `walked_m` on both sides of the seam.
        pub fn matched_notch_command(
            &self,
            template: &GarmentTemplate,
            walked_m: f64,
            length_m: f64,
            kind: NotchKind,
        ) -> Result<Command, String> {
            let readout = self.walk(template, walked_m);
            let edge_a = readout
                .edge_a
                .ok_or_else(|| "Side A needs a named polygon boundary for a notch".to_owned())?;
            let edge_b = readout
                .edge_b
                .ok_or_else(|| "Side B needs a named polygon boundary for a notch".to_owned())?;
            let notch_a = Notch::new(readout.boundary_t_a, length_m, kind);
            let notch_b = Notch::new(readout.boundary_t_b, length_m, kind);
            for (panel_id, edge, notch) in [
                (&readout.panel_a_id, &edge_a, &notch_a),
                (&readout.panel_b_id, &edge_b, &notch_b),
            ] {
                let panel = template
                    .panels
                    .iter()
                    .find(|p| &p.id == panel_id)
                    .ok_or("Panel not found")?;
                let poly = panel
                    .polygon
                    .as_ref()
                    .ok_or("Notches require an editable polygon panel")?;
                let pts = poly
                    .closed_boundary(edge)
                    .ok_or("Notch boundary must be an outer edge or hole rim")?;
                markings::validate_notch(notch, markings::polyline_length(&pts))?;
            }
            Ok(Command::SetNotchPair {
                panel_a: readout.panel_a_id,
                edge_a,
                notch_a,
                panel_b: readout.panel_b_id,
                edge_b,
                notch_b,
            })
        }
    }
}
