//! Pattern display overlays for the 2D board: piece names, outline segment lengths, the grid and
//! the avatar's front silhouette. Everything here is presentation only: it reads the template and
//! the collider surface and never writes a material coordinate, a placement or the history.
use super::i18n::Language;
use eframe::egui::{Color32, Pos2, Rect};
use fashioncraft::{
    authoring,
    avatar::SurfaceMesh,
    garment::{
        curves, markings,
        polygon::PolygonPattern,
        print_pdf::{PAGE_MARGIN_MM, Paper},
        template::CutInfo,
    },
};
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// What the pattern board draws besides the pieces. Stored in the preferences file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct PatternDisplay {
    /// Piece name above each piece.
    pub(super) names: bool,
    /// Rest length of every outline segment, beside the segment.
    pub(super) lengths: bool,
    /// The board grid and its scale readout.
    pub(super) grid: bool,
    /// The avatar seen from the front, behind the pieces.
    pub(super) silhouette: bool,
    /// Rulers along the top and left edges of the board.
    pub(super) rulers: bool,
    /// Guidelines (drawn and snapped to).
    pub(super) guides: bool,
    /// Unit the rulers and guide readouts use.
    pub(super) ruler_unit: super::board_guides::RulerUnit,
    /// Distances to the piece outline from the cursor (internal-line tool) and from the
    /// selected internal line.
    pub(super) measurements: bool,
    /// The board surface: the dark Graphite board (default) or Paper, a light cutting-table
    /// sheet. Only the 2D canvas changes; menus and panels keep the application theme. Saved
    /// under its historical name so older preference files keep their choice.
    #[serde(rename = "white_sheet")]
    pub(super) paper: bool,
    /// Each piece's grain line, with an arrow at each end.
    pub(super) grain: bool,
    /// A numbered chip in the seam's colour beside each sewn edge, the same number on both
    /// sides of the seam.
    pub(super) seam_chips: bool,
    /// The dashed guide lines between the sewn sides of every seam. Off by default: the chips
    /// pair the edges, and the chosen or hovered seam always shows its lines.
    pub(super) seam_lines: bool,
    /// The pages of a 1:1 print over the board: the pieces as arranged, tiled on the paper
    /// below, with page names, margins, registration marks and a 100 mm test square.
    pub(super) print_tiles: bool,
    /// The paper of the print tiles.
    pub(super) print_paper: TilePaper,
    /// Print tiles on landscape pages.
    pub(super) print_landscape: bool,
}

/// The cut sheets the board's print tiles can show, from a home printer to a print shop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum TilePaper {
    #[default]
    A4,
    Letter,
    A3,
    A0,
}

impl TilePaper {
    pub(super) const ALL: [Self; 4] = [Self::A4, Self::Letter, Self::A3, Self::A0];
    /// The print's paper, whose size the tiles use.
    pub(super) fn paper(self) -> Paper {
        match self {
            Self::A4 => Paper::A4,
            Self::Letter => Paper::Letter,
            Self::A3 => Paper::A3,
            Self::A0 => Paper::A0,
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::Letter => "Letter",
            Self::A3 => "A3",
            Self::A0 => "A0",
        }
    }
}

/// The board's colours for one surface: background, the three grid levels, piece fills and
/// the avatar silhouette.
pub(super) struct BoardColors {
    pub(super) background: Color32,
    /// Grid lines from the finest visible level (10 mm) to the major one (100 mm).
    pub(super) grid: [Color32; 3],
    pub(super) piece: Color32,
    pub(super) selected: Color32,
    /// Fill of the piece under the pointer: a faint selection tint, lighter than the selection.
    pub(super) hover: Color32,
    pub(super) locked: Color32,
    /// Opaque: the silhouette's front and back triangles overlap.
    pub(super) silhouette: Color32,
    /// Secondary text and marks drawn straight on the board: scale bar, size readout.
    pub(super) muted: Color32,
    /// The sewing line, the piece's editable outline: the line that leads on screen.
    pub(super) sew: Color32,
    /// The cutting line around the seam allowance.
    pub(super) cut: Color32,
    /// Grain lines and internal lines.
    pub(super) grain: Color32,
    /// Notch marks.
    pub(super) notch: Color32,
    /// A piece's name and the line under it.
    pub(super) label: Color32,
    pub(super) label_sub: Color32,
    /// The selection: outline, nodes and the chosen piece's name. Fuchsia, used for nothing
    /// else on the board.
    pub(super) selection: Color32,
    /// Lines of pieces locked in 2D.
    pub(super) locked_ink: Color32,
    /// Length pills: fill, border and text.
    pub(super) pill_fill: Color32,
    pub(super) pill_stroke: Color32,
    pub(super) pill_text: Color32,
    /// A seam whose sides differ in length.
    pub(super) warn: Color32,
    /// Print tiles: the paper, the trim frames and the page names and marks.
    pub(super) sheet: Color32,
    pub(super) sheet_line: Color32,
    pub(super) sheet_mark: Color32,
    /// Bézier tangent handles on curves and internal lines.
    pub(super) handle: Color32,
    /// Selected internal-line anchor dots.
    pub(super) anchor: Color32,
    /// Freehand contour preview stroke, closing-segment stroke, and fit errors.
    pub(super) freehand: Color32,
    pub(super) freehand_close: Color32,
    pub(super) error: Color32,
    /// Piece rotation handle and readout text in Edit mode.
    pub(super) rotate_handle: Color32,
    /// Picked sewing endpoint highlight.
    pub(super) seam_end: Color32,
    /// Floating snap-target pill next to the pointer.
    pub(super) snap_chip_fill: Color32,
    pub(super) snap_chip_ink: Color32,
}

/// Selection fuchsia.
pub(super) const FUCHSIA: Color32 = Color32::from_rgb(0xdd, 0x2c, 0xce);
/// Selection fuchsia lightened for strokes on the dark board.
pub(super) const FUCHSIA_INK: Color32 = Color32::from_rgb(0xe6, 0x5f, 0xd9);
/// Selection fuchsia deepened for crisp contrast on warm Paper (`#f4f1ea`).
pub(super) const FUCHSIA_PAPER: Color32 = Color32::from_rgb(0xc4, 0x18, 0xb4);

/// Graphite board: the sunken board tone of the dark interface.
const GRAPHITE: Color32 = Color32::from_rgb(0x1f, 0x20, 0x23);
/// Paper board: a warm cutting-table sheet.
const PAPER: Color32 = Color32::from_rgb(0xf4, 0xf1, 0xea);

/// `rgb` at `alpha` (0–1), unmultiplied.
const fn tint(r: u8, g: u8, b: u8, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, (alpha * 255. + 0.5) as u8)
}

impl PatternDisplay {
    pub(super) fn colors(&self) -> BoardColors {
        if self.paper {
            // Blue-grey ruling, as printed pattern paper.
            BoardColors {
                background: PAPER,
                grid: [
                    tint(34, 74, 120, 0.085),
                    tint(34, 74, 120, 0.19),
                    tint(34, 74, 120, 0.34),
                ],
                piece: tint(255, 254, 250, 0.68),
                selected: tint(0xc4, 0x18, 0xb4, 0.10),
                hover: tint(0xc4, 0x18, 0xb4, 0.055),
                locked: tint(255, 254, 250, 0.38),
                silhouette: Color32::from_rgb(0xc9, 0xc1, 0xb0),
                muted: Color32::from_rgb(0x45, 0x48, 0x51),
                sew: Color32::from_rgb(0x14, 0x15, 0x19),
                cut: Color32::from_rgb(0x3a, 0x3c, 0x43),
                grain: Color32::from_rgb(0x3a, 0x3c, 0x43),
                notch: Color32::from_rgb(0x14, 0x15, 0x19),
                label: Color32::from_rgb(0x14, 0x15, 0x19),
                label_sub: Color32::from_rgb(0x45, 0x48, 0x51),
                selection: FUCHSIA_PAPER,
                locked_ink: Color32::from_rgb(0x78, 0x7a, 0x82),
                pill_fill: Color32::WHITE,
                pill_stroke: tint(20, 21, 25, 0.24),
                pill_text: Color32::from_rgb(0x17, 0x18, 0x1b),
                warn: Color32::from_rgb(0xa3, 0x62, 0x00),
                sheet: tint(255, 255, 255, 0.45),
                sheet_line: Color32::from_rgb(0x88, 0x8d, 0x98),
                sheet_mark: Color32::from_rgb(0x4f, 0x54, 0x5e),
                handle: Color32::from_rgb(0x0f, 0x69, 0xc9),
                anchor: Color32::from_rgb(0xa6, 0x60, 0x00),
                freehand: Color32::from_rgb(0x00, 0x73, 0xa3),
                freehand_close: Color32::from_rgb(0xb8, 0x54, 0x00),
                error: Color32::from_rgb(0xb3, 0x26, 0x1e),
                rotate_handle: Color32::from_rgb(0x9a, 0x52, 0x00),
                seam_end: Color32::from_rgb(0xc2, 0x1e, 0x78),
                snap_chip_fill: Color32::from_rgb(0xa0, 0x12, 0x8f),
                snap_chip_ink: Color32::WHITE,
            }
        } else {
            BoardColors {
                background: GRAPHITE,
                grid: [
                    tint(255, 255, 255, 0.03),
                    tint(255, 255, 255, 0.06),
                    tint(255, 255, 255, 0.095),
                ],
                piece: tint(226, 219, 206, 0.075),
                selected: tint(0xdd, 0x2c, 0xce, 0.075),
                hover: tint(226, 219, 206, 0.11),
                locked: tint(226, 219, 206, 0.035),
                silhouette: Color32::from_rgb(0x37, 0x39, 0x40),
                muted: Color32::from_rgb(0xa4, 0xa6, 0xad),
                sew: Color32::from_rgb(0xde, 0xdf, 0xe3),
                cut: tint(232, 232, 234, 0.5),
                grain: Color32::from_rgb(0xc9, 0xca, 0xd0),
                notch: Color32::from_rgb(0xf0, 0xf0, 0xf2),
                label: Color32::from_rgb(0xec, 0xec, 0xee),
                label_sub: Color32::from_rgb(0xa4, 0xa6, 0xad),
                selection: FUCHSIA_INK,
                locked_ink: Color32::from_rgb(0x70, 0x72, 0x7a),
                pill_fill: tint(31, 32, 35, 0.94),
                pill_stroke: tint(255, 255, 255, 0.13),
                pill_text: Color32::from_rgb(0xe3, 0xe3, 0xe6),
                warn: Color32::from_rgb(0xff, 0xc1, 0x4d),
                sheet: tint(251, 250, 247, 0.035),
                sheet_line: tint(255, 255, 255, 0.28),
                sheet_mark: Color32::from_rgb(0x9a, 0x9d, 0xa6),
                handle: Color32::from_rgb(0x93, 0xd3, 0xf5),
                anchor: Color32::GOLD,
                freehand: Color32::from_rgb(82, 200, 230),
                freehand_close: Color32::from_rgb(242, 169, 67),
                error: Color32::from_rgb(255, 160, 140),
                rotate_handle: Color32::from_rgb(0xf0, 0x96, 0x1a),
                seam_end: Color32::from_rgb(248, 117, 188),
                snap_chip_fill: FUCHSIA_INK,
                snap_chip_ink: Color32::from_rgb(0x1b, 0x1b, 0x1f),
            }
        }
    }
}

/// Grid spacing never closer than this on screen, pixels: finer levels fade out instead.
pub(super) const GRID_MIN_PX: f64 = 6.;

/// The metric grid's levels at a zoom, finest first, in metres: 10, 50 and 100 mm while each
/// is at least [`GRID_MIN_PX`] apart, giving way to 500 mm and 1 m when zoomed far out. At most
/// three levels; each one divides the next.
pub(super) fn grid_levels(pixels_per_metre: f32) -> Vec<f64> {
    [0.01, 0.05, 0.1, 0.5, 1.]
        .into_iter()
        .filter(|step| step * f64::from(pixels_per_metre) >= GRID_MIN_PX)
        .take(3)
        .collect()
}

/// Which colour a grid line `k` steps of `levels[0]` from the origin takes, as an index into
/// [`BoardColors::grid`]: 2 for the coarsest visible level, then 1 and 0, so the major line
/// always reads strongest whatever the zoom.
pub(super) fn grid_tier(k: i64, levels: &[f64]) -> usize {
    let Some(&fine) = levels.first() else {
        return 2;
    };
    let level = levels
        .iter()
        .rposition(|step| k.rem_euclid((step / fine).round().max(1.) as i64) == 0)
        .unwrap_or(0);
    2 - (levels.len() - 1 - level).min(2)
}

impl Default for PatternDisplay {
    fn default() -> Self {
        Self {
            names: true,
            lengths: false,
            grid: true,
            silhouette: true,
            rulers: false,
            guides: true,
            ruler_unit: Default::default(),
            measurements: true,
            paper: false,
            grain: true,
            seam_chips: true,
            seam_lines: false,
            print_tiles: false,
            print_paper: TilePaper::A4,
            print_landscape: false,
        }
    }
}

/// The cutting line under a piece's name on the board, as a cutting list says it: how many to
/// cut, then on the fold or as a mirrored pair. `on_fold` is whether the fold boundary is
/// valid ([`Panel::fold_line`](fashioncraft::garment::template::Panel::fold_line)).
pub(super) fn cut_label(language: Language, cutting: &CutInfo, on_fold: bool) -> String {
    let total = cutting.right + cutting.left;
    let mut text = match language {
        Language::Spanish => format!("Cortar ×{total}"),
        Language::Chinese => format!("裁剪 ×{total}"),
        Language::Portuguese => format!("Cortar ×{total}"),
        Language::English => format!("Cut ×{total}"),
    };
    if on_fold {
        text.push_str(match language {
            Language::Spanish => " · Al doblez",
            Language::Chinese => " · 对折裁剪",
            Language::Portuguese => " · Na dobra",
            Language::English => " · On fold",
        });
    }
    if cutting.left > 0 {
        if cutting.right == cutting.left {
            text.push_str(match language {
                Language::Spanish => " · Par simétrico",
                Language::Chinese => " · 镜像对",
                Language::Portuguese => " · Par simétrico",
                Language::English => " · Mirrored pair",
            });
        } else if cutting.right == 0 {
            text.push_str(match language {
                Language::Spanish => " · En espejo",
                Language::Chinese => " · 镜像",
                Language::Portuguese => " · Em espelho",
                Language::English => " · Mirrored",
            });
        } else {
            text.push_str(&match language {
                Language::Spanish => format!(" · {} + {} en espejo", cutting.right, cutting.left),
                Language::Chinese => format!(" · {} + {} 镜像", cutting.right, cutting.left),
                Language::Portuguese => {
                    format!(" · {} + {} em espelho", cutting.right, cutting.left)
                }
                Language::English => format!(" · {} + {} mirrored", cutting.right, cutting.left),
            });
        }
    }
    text
}

/// Where a piece's label and its grain line go on screen (pixels), so they never cross.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LabelLayout {
    /// Centre of the label block.
    pub(super) centre: DVec2,
    /// The grain line's visible pieces: the whole line, or the line broken around the label.
    /// The arrowheads stay at the line's true ends.
    pub(super) grain: Vec<[DVec2; 2]>,
}

/// Room kept between the label and the grain line, pixels.
pub(super) const LABEL_GAP_PX: f64 = 5.;
/// Shortest grain stub left on each side of a label it passes through, pixels: room for the
/// arrowhead, so the label can stay centred on the piece at modest zooms.
const GRAIN_STUB_PX: f64 = 7.;

/// Lays a label of `size` (pixels) out at a piece's middle `centre` with its grain line `grain`
/// (screen pixels, centred on the piece). A grain line that runs mostly up and down passes
/// behind the label and is broken around it, keeping both halves equal; a mostly level one, or
/// one too short to break, stays whole and the label sits just above it.
pub(super) fn label_layout(centre: DVec2, grain: Option<[DVec2; 2]>, size: DVec2) -> LabelLayout {
    let Some([a, b]) = grain else {
        return LabelLayout {
            centre,
            grain: vec![],
        };
    };
    let middle = (a + b) * 0.5;
    let along = b - a;
    let length = along.length();
    let u = along.normalize_or_zero();
    let (hw, hh) = (size.x * 0.5, size.y * 0.5);
    if u == DVec2::ZERO {
        return LabelLayout {
            centre,
            grain: vec![],
        };
    }
    if u.y.abs() >= u.x.abs() {
        // Half of the label's extent along the line, where the line leaves the label box.
        let reach = (if u.x.abs() > 1e-9 {
            hw / u.x.abs()
        } else {
            f64::INFINITY
        })
        .min(if u.y.abs() > 1e-9 {
            hh / u.y.abs()
        } else {
            f64::INFINITY
        }) + LABEL_GAP_PX;
        if length * 0.5 - reach >= GRAIN_STUB_PX {
            return LabelLayout {
                centre: middle,
                grain: vec![[a, middle - u * reach], [middle + u * reach, b]],
            };
        }
    }
    // Beside the line, on its upper side on screen.
    let mut normal = DVec2::new(u.y, -u.x);
    if normal.y > 0. || (normal.y == 0. && normal.x < 0.) {
        normal = -normal;
    }
    let offset = normal.x.abs() * hw + normal.y.abs() * hh + LABEL_GAP_PX;
    LabelLayout {
        centre: middle + normal * offset,
        grain: vec![[a, b]],
    }
}

/// The width of the closed outline `ring` along the level line through `at` (screen pixels):
/// the span between the outline crossings on either side of `at`. `None` when `at` lies
/// outside the outline. A label is fitted to this, not to the piece's bounding box, so it
/// stays clear of sleeves and slanted sides.
pub(super) fn level_span(ring: &[DVec2], at: DVec2) -> Option<f64> {
    let mut xs: Vec<f64> = (0..ring.len())
        .filter_map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            ((a.y <= at.y) != (b.y <= at.y)).then(|| a.x + (at.y - a.y) / (b.y - a.y) * (b.x - a.x))
        })
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>()
        .0
        .iter()
        .find(|[left, right]| *left <= at.x && at.x <= *right)
        .map(|[left, right]| right - left)
}

/// Seam colours on Graphite, in seam order. None is near the selection fuchsia, so a sewn edge
/// never reads as a selected one.
const SEAM_GRAPHITE: [Color32; 7] = [
    Color32::from_rgb(0x6c, 0xb4, 0xff),
    Color32::from_rgb(0xf5, 0xb5, 0x4a),
    Color32::from_rgb(0x5f, 0xd3, 0xa0),
    Color32::from_rgb(0xff, 0x8a, 0x6b),
    Color32::from_rgb(0xa9, 0x9b, 0xff),
    Color32::from_rgb(0xd4, 0xc0, 0x8a),
    Color32::from_rgb(0x9b, 0xd4, 0x6a),
];
/// The same seven hues, darkened to read on Paper.
const SEAM_PAPER: [Color32; 7] = [
    Color32::from_rgb(0x1f, 0x6f, 0xd1),
    Color32::from_rgb(0xa3, 0x5f, 0x00),
    Color32::from_rgb(0x0f, 0x7f, 0x58),
    Color32::from_rgb(0xc2, 0x41, 0x2d),
    Color32::from_rgb(0x6a, 0x4f, 0xd6),
    Color32::from_rgb(0x7c, 0x64, 0x20),
    Color32::from_rgb(0x3f, 0x7d, 0x12),
];

/// The colour of the seam at `index` in the garment's seam list: the chip numbered `index + 1`
/// on the board, in the seam list and in 3D all share it.
pub(super) fn seam_tone(index: usize, paper: bool) -> Color32 {
    let palette = if paper { &SEAM_PAPER } else { &SEAM_GRAPHITE };
    palette[index % palette.len()]
}

/// Ink for the number on a seam chip: dark on Graphite's light tones, white on Paper's.
pub(super) fn chip_ink(paper: bool) -> Color32 {
    if paper {
        Color32::WHITE
    } else {
        Color32::from_rgb(0x14, 0x14, 0x17)
    }
}

/// Two sewn sides differing by more than this, metres, with no ease allowed, are flagged.
pub(super) const SEAM_MISMATCH_M: f64 = 0.001;

/// Whether a seam's sides `(a, b)` (metres) differ enough to flag: more than
/// [`SEAM_MISMATCH_M`] apart without ease allowed. Eased seams gather on purpose.
pub(super) fn seam_mismatched(lengths: (f64, f64), allow_ease: bool) -> bool {
    !allow_ease && (lengths.0 - lengths.1).abs() > SEAM_MISMATCH_M
}

/// One label that wants a place on the board: the screen boxes it may take, in order of
/// preference (pixels, min and max corners).
pub(super) type Candidates = Vec<[DVec2; 2]>;

/// Places labels without overlap: each takes its first candidate box clear of the `fixed`
/// boxes and of the labels placed before it, or none when every candidate is taken. Returns
/// the chosen candidate index per label. Labels earlier in the list win.
pub(super) fn stagger(fixed: &[[DVec2; 2]], labels: &[Candidates]) -> Vec<Option<usize>> {
    let overlaps = |a: &[DVec2; 2], b: &[DVec2; 2]| {
        a[0].x < b[1].x && b[0].x < a[1].x && a[0].y < b[1].y && b[0].y < a[1].y
    };
    let mut taken: Vec<[DVec2; 2]> = fixed.to_vec();
    labels
        .iter()
        .map(|candidates| {
            let pick = candidates
                .iter()
                .position(|c| !taken.iter().any(|t| overlaps(c, t)))?;
            taken.push(candidates[pick]);
            Some(pick)
        })
        .collect()
}

/// Where along a segment a length pill may sit, as arclength fractions, in order of preference:
/// the middle first, then staggered towards the ends.
pub(super) const PILL_STOPS: [f64; 5] = [0.5, 0.32, 0.68, 0.2, 0.8];

/// +1 when the outline runs counter-clockwise in material coordinates, −1 otherwise: the sign
/// that turns a segment's tangent into its outward normal.
pub(super) fn outline_side(polygon: &PolygonPattern) -> f64 {
    let area: f64 = (0..polygon.points.len())
        .map(|i| {
            let a = polygon.points[i];
            let b = polygon.points[(i + 1) % polygon.points.len()];
            a.perp_dot(b)
        })
        .sum();
    if area >= 0. { 1. } else { -1. }
}

/// The point at arclength fraction `t` of a sampled boundary and the unit normal there on the
/// `side` of [`outline_side`] (outward for an outline segment).
pub(super) fn boundary_anchor(points: &[DVec2], t: f64, side: f64) -> (DVec2, DVec2) {
    let at = curves::arclength_point(points, t);
    let ahead = curves::arclength_point(points, (t + 0.03).min(1.))
        - curves::arclength_point(points, (t - 0.03).max(0.));
    let tangent = if ahead.length_squared() > 1e-18 {
        ahead
    } else {
        points[points.len() - 1] - points[0]
    };
    (
        at,
        (DVec2::new(tangent.y, -tangent.x) * side).normalize_or_zero(),
    )
}

/// The seam status line of the pieces panel: ready to sew, or how many seams differ in length.
pub(super) fn sew_status(language: Language, mismatched: usize) -> String {
    match (language, mismatched) {
        (Language::English, 0) => "Ready to sew".into(),
        (Language::English, 1) => "1 seam differs in length".into(),
        (Language::English, n) => format!("{n} seams differ in length"),
        (Language::Spanish, 0) => "Listo para coser".into(),
        (Language::Spanish, 1) => "1 costura con diferencia de largo".into(),
        (Language::Spanish, n) => format!("{n} costuras con diferencia de largo"),
        // Chinese has no plural forms: one line counts for every number.
        (Language::Chinese, 0) => "可以缝合".into(),
        (Language::Chinese, n) => format!("{n} 条缝线长度不一致"),
        (Language::Portuguese, 0) => "Pronta para costurar".into(),
        (Language::Portuguese, 1) => "1 costura com comprimento diferente".into(),
        (Language::Portuguese, n) => format!("{n} costuras com comprimento diferente"),
    }
}

/// A signed length difference in millimetres, one decimal, with a true minus sign.
pub(super) fn delta_text(delta_m: f64) -> String {
    format!("{:+.1}", authoring::m_to_mm(delta_m)).replacen('-', "\u{2212}", 1)
}

/// How a piece is cut, as the pieces panel shows it: the count and a short note (on the fold,
/// pair, mirrored), or none.
pub(super) fn cut_badge(
    language: Language,
    cutting: &CutInfo,
    on_fold: bool,
) -> (String, Option<&'static str>) {
    let note = if on_fold {
        Some(match language {
            Language::Spanish => "Al doblez",
            Language::Chinese => "对折裁剪",
            Language::Portuguese => "Na dobra",
            Language::English => "On fold",
        })
    } else if cutting.left > 0 && cutting.left == cutting.right {
        Some(match language {
            Language::Spanish => "Par",
            Language::Chinese => "成对",
            Language::Portuguese => "Par",
            Language::English => "Pair",
        })
    } else if cutting.left > 0 {
        Some(match language {
            Language::Spanish => "Espejo",
            Language::Chinese => "镜像",
            Language::Portuguese => "Espelho",
            Language::English => "Mirrored",
        })
    } else {
        None
    };
    (format!("×{}", cutting.right + cutting.left), note)
}

/// Fits `outline` (any units, y down) into `frame`, centred and keeping its proportions: the
/// pieces panel's thumbnail. Empty for a degenerate outline.
pub(super) fn thumbnail(outline: &[DVec2], frame: [DVec2; 2]) -> Vec<DVec2> {
    let Some((lo, hi)) = authoring::arrange2d::bounds(outline) else {
        return vec![];
    };
    let size = hi - lo;
    if size.x <= 0. && size.y <= 0. {
        return vec![];
    }
    let room = frame[1] - frame[0];
    let scale = (room.x / size.x.max(1e-12)).min(room.y / size.y.max(1e-12));
    let offset = frame[0] + (room - size * scale) * 0.5;
    outline.iter().map(|p| offset + (*p - lo) * scale).collect()
}

/// Label for one outline segment, in the piece's local material frame (metres).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SegmentLabel {
    pub(super) edge: String,
    /// Arclength midpoint of the segment.
    pub(super) at: DVec2,
    /// Unit direction pointing away from the piece at the midpoint.
    pub(super) outward: DVec2,
    /// Sampled rest length in metres, the value `authoring::edge_length` reports.
    pub(super) length_m: f64,
}

/// One label per outline segment. Lengths use the same sampling as the mesher, the seam
/// compiler and the inspector, so the board never disagrees with the length card. Holes and
/// internal lines are not labelled. A malformed outline yields no labels.
pub(super) fn segment_labels(polygon: &PolygonPattern) -> Vec<SegmentLabel> {
    // Orientation from the signed area, so a clockwise hand-edited outline still gets its
    // labels outside rather than inside.
    let area: f64 = (0..polygon.points.len())
        .map(|i| {
            let a = polygon.points[i];
            let b = polygon.points[(i + 1) % polygon.points.len()];
            a.perp_dot(b)
        })
        .sum();
    let side = if area >= 0. { 1. } else { -1. };
    let mut labels = Vec::with_capacity(polygon.edges.len());
    for (k, edge) in polygon.edges.iter().enumerate() {
        let Ok(points) = polygon.edge_points(k) else {
            return Vec::new();
        };
        let Ok(length_m) = authoring::edge_length(polygon, edge) else {
            return Vec::new();
        };
        let at = curves::arclength_point(&points, 0.5);
        let ahead = curves::arclength_point(&points, 0.55) - curves::arclength_point(&points, 0.45);
        let tangent = if ahead.length_squared() > 1e-18 {
            ahead
        } else {
            points[points.len() - 1] - points[0]
        };
        let outward = (DVec2::new(tangent.y, -tangent.x) * side).normalize_or_zero();
        labels.push(SegmentLabel {
            edge: edge.clone(),
            at,
            outward,
            length_m,
        });
    }
    labels
}

/// Whether a segment is long enough on screen to carry its label: the label must fit along
/// the segment with a little room to spare, otherwise labels of short neighbours pile up.
pub(super) fn label_fits(length_m: f64, pixels_per_metre: f32, label_width_px: f32) -> bool {
    let on_screen = length_m * f64::from(pixels_per_metre);
    on_screen.is_finite() && on_screen >= f64::from(label_width_px) + 8.
}

/// A piece's grain line on the board, in board metres: the line the DXF export writes
/// (`markings::grain_line`, through the middle of the outline along `grain_degrees`), carried
/// with the piece by its board origin and its 2D rotation. Presentation only.
pub(super) fn board_grain_line(
    outline: &[DVec2],
    grain_degrees: f64,
    origin: DVec2,
    rotation_degrees: f64,
) -> Option<[DVec2; 2]> {
    if outline.len() < 3 || !grain_degrees.is_finite() {
        return None;
    }
    let line = markings::grain_line(outline, grain_degrees)
        .map(|p| origin + authoring::rotate_2d(p, rotation_degrees));
    (line[0].is_finite() && line[1].is_finite() && line[0].distance(line[1]) > 1e-9).then_some(line)
}

/// The two open arrowheads of a grain line drawn from `a` to `b` on screen, each as a
/// three-point polyline (barb, tip, barb) with barbs `size` pixels long at 25° to the line:
/// the head at `b` first, then the one at `a`.
pub(super) fn grain_arrowheads(a: DVec2, b: DVec2, size: f64) -> [[DVec2; 3]; 2] {
    let d = (b - a).normalize_or_zero();
    let head = |tip: DVec2, back: DVec2| {
        [
            tip + authoring::rotate_2d(back, 25.) * size,
            tip,
            tip + authoring::rotate_2d(back, -25.) * size,
        ]
    };
    [head(b, -d), head(a, d)]
}

/// Front silhouette of the avatar in fixed 2D board coordinates (metres, `v` down).
///
/// The body is centred on `u = 0` and the top of the head sits on `v = 0`, independent of any
/// pattern piece's 2D layout or 3D placement so moving pieces never moves the avatar.
pub(super) fn silhouette_uv(surface: &SurfaceMesh) -> Vec<DVec2> {
    let top = silhouette_top(surface);
    surface
        .vertices
        .iter()
        .map(|v| DVec2::new(v.x, top - v.y))
        .collect()
}

/// Highest `y` of `surface` (metres), mapped to `v = 0` on the 2D board.
fn silhouette_top(surface: &SurfaceMesh) -> f64 {
    surface
        .vertices
        .iter()
        .map(|v| v.y)
        .fold(f64::NEG_INFINITY, f64::max)
}

/// The body levels (bust, waist, hip heights in metres, as the avatar's girths are taken) as
/// `v` coordinates in the fixed board silhouette frame.
pub(super) fn silhouette_levels(surface: &SurfaceMesh, heights: [f64; 3]) -> [f64; 3] {
    let top = silhouette_top(surface);
    heights.map(|y| top - y)
}

/// The part of the segment `a`–`b` inside `rect` (Liang–Barsky), or none when it misses it.
pub(super) fn clip_segment(rect: Rect, a: Pos2, b: Pos2) -> Option<[Pos2; 2]> {
    let d = b - a;
    let (mut t0, mut t1) = (0f32, 1f32);
    for (p, q) in [
        (-d.x, a.x - rect.min.x),
        (d.x, rect.max.x - a.x),
        (-d.y, a.y - rect.min.y),
        (d.y, rect.max.y - a.y),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0. {
            t0 = t0.max(r);
        } else {
            t1 = t1.min(r);
        }
        if t0 > t1 {
            return None;
        }
    }
    (t0.is_finite() && t1.is_finite()).then(|| [a + d * t0, a + d * t1])
}

/// Side of the test square the print tiles show, metres.
pub(super) const TILE_TEST_SQUARE_M: f64 = 0.1;

/// The pages of a 1:1 print over a board extent, in board metres: adjacent printable areas
/// (each page less its margins, which are trimmed off before the pages are butted together)
/// from the extent's top-left corner, as the print tiles its sheet.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TileGrid {
    pub(super) origin: DVec2,
    /// Printable area of one page.
    pub(super) tile: DVec2,
    /// The paper margin around it.
    pub(super) margin: f64,
    pub(super) rows: usize,
    pub(super) columns: usize,
}

/// Most pages the board draws: past this the tiles would be a grey wash.
pub(super) const MAX_TILES: usize = 2500;

impl TileGrid {
    /// Page `row`, `column` as a rectangle of board metres.
    pub(super) fn page(&self, row: usize, column: usize) -> [DVec2; 2] {
        let lo = self.origin + DVec2::new(column as f64, row as f64) * self.tile;
        [lo, lo + self.tile]
    }
}

/// The page grid for pieces spanning `lo`–`hi` (board metres) on `paper`, portrait or
/// `landscape`, with the print's page margin. None for an empty or unbounded extent or one
/// needing more than [`MAX_TILES`] pages.
pub(super) fn tile_grid(
    lo: DVec2,
    hi: DVec2,
    paper: TilePaper,
    landscape: bool,
) -> Option<TileGrid> {
    let size = paper.paper().size_mm()?;
    let size = if landscape {
        DVec2::new(size.y, size.x)
    } else {
        size
    };
    let tile = (size - DVec2::splat(2. * PAGE_MARGIN_MM)) / 1000.;
    let extent = hi - lo;
    if !lo.is_finite() || !extent.is_finite() || extent.min_element() < 0. {
        return None;
    }
    let count = |length: f64, step: f64| (length / step - 1e-9).ceil().max(1.);
    let (columns, rows) = (count(extent.x, tile.x), count(extent.y, tile.y));
    if columns * rows > MAX_TILES as f64 {
        return None;
    }
    Some(TileGrid {
        origin: lo,
        tile,
        margin: PAGE_MARGIN_MM / 1000.,
        rows: rows as usize,
        columns: columns as usize,
    })
}

/// A page's name as the print writes it: its row as letters (A, B, … Z, AA, …) and its
/// column from 1, so the top-left page is A1.
pub(super) fn tile_name(row: usize, column: usize) -> String {
    let mut letters = vec![];
    let mut r = row;
    loop {
        letters.push(b'A' + (r % 26) as u8);
        if r < 26 {
            break;
        }
        r = r / 26 - 1;
    }
    letters.reverse();
    format!("{}{}", String::from_utf8_lossy(&letters), column + 1)
}

/// Whether the rectangles `a` and `b` (min, max) overlap.
fn overlaps(a: [DVec2; 2], b: [DVec2; 2]) -> bool {
    a[0].x < b[1].x && a[1].x > b[0].x && a[0].y < b[1].y && a[1].y > b[0].y
}

/// Whether a page holds any of the pieces' boxes: the print leaves empty pages out.
pub(super) fn page_used(page: [DVec2; 2], pieces: &[[DVec2; 2]]) -> bool {
    pieces.iter().any(|p| overlaps(page, *p))
}

/// Where a square of `side` goes inside `page`, `inset` from its edges: the first corner
/// (bottom right, bottom left, top right, top left) clear of the pieces, else bottom right,
/// as the print places its test square. Its min corner; none when it does not fit.
pub(super) fn test_square_corner(
    page: [DVec2; 2],
    side: f64,
    inset: f64,
    pieces: &[[DVec2; 2]],
) -> Option<DVec2> {
    let [lo, hi] = page;
    if hi.x - lo.x < side + 2. * inset || hi.y - lo.y < side + 2. * inset {
        return None;
    }
    let corners = [
        DVec2::new(hi.x - inset - side, hi.y - inset - side),
        DVec2::new(lo.x + inset, hi.y - inset - side),
        DVec2::new(hi.x - inset - side, lo.y + inset),
        DVec2::new(lo.x + inset, lo.y + inset),
    ];
    Some(
        corners
            .into_iter()
            .find(|c| {
                !pieces
                    .iter()
                    .any(|p| overlaps([*c, *c + DVec2::splat(side)], *p))
            })
            .unwrap_or(corners[0]),
    )
}

/// Depth of the fold bracket from the fold line, screen pixels.
pub(super) const FOLD_BRACKET_PX: f64 = 18.;

/// The mark beside a boundary cut on the fold, in screen pixels: a bracket whose two legs end
/// in arrowheads on the fold, and where its "On fold" text goes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FoldMark {
    /// The bracket as one polyline: from the fold, in to the bar, along it and back out.
    pub(super) bracket: [DVec2; 4],
    /// The two arrowheads, tip first; each tip lies on the fold.
    pub(super) heads: [[DVec2; 3]; 2],
    /// Centre of the text, between the fold and the bar.
    pub(super) text_at: DVec2,
    /// Angle of the text along the fold, radians clockwise on screen, kept readable
    /// (never upside down).
    pub(super) text_angle: f64,
}

/// The fold mark for the fold `a`–`b` (screen pixels) on the side of `inside`, a point of the
/// piece, with the bracket `depth` pixels in. The legs stand at 30 % and 70 % of the fold.
/// None when the fold is too short on screen to carry a readable mark.
pub(super) fn fold_mark(a: DVec2, b: DVec2, inside: DVec2, depth: f64) -> Option<FoldMark> {
    let along = b - a;
    let length = along.length();
    if !length.is_finite() || !depth.is_finite() || depth <= 0. || length < 4. * depth {
        return None;
    }
    let t = along / length;
    let mut n = DVec2::new(-t.y, t.x);
    if (inside - a).dot(n) < 0. {
        n = -n;
    }
    let (p, q) = (a + along * 0.3, a + along * 0.7);
    let head = |tip: DVec2| {
        let (h, w) = (depth * 0.36, depth * 0.17);
        [tip, tip + n * h + t * w, tip + n * h - t * w]
    };
    let mut angle = t.y.atan2(t.x);
    if angle > std::f64::consts::FRAC_PI_2 {
        angle -= std::f64::consts::PI;
    } else if angle <= -std::f64::consts::FRAC_PI_2 {
        angle += std::f64::consts::PI;
    }
    Some(FoldMark {
        bracket: [p, p + n * depth, q + n * depth, q],
        heads: [head(p), head(q)],
        text_at: (a + b) * 0.5 + n * depth * 0.5,
        text_angle: angle,
    })
}

#[cfg(test)]
fn srgb_luminance(c: Color32) -> f32 {
    let ch = |v: u8| {
        let x = f32::from(v) / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

#[cfg(test)]
pub(super) fn composite_over(fg: Color32, bg: Color32) -> Color32 {
    if fg.a() == 255 {
        return fg;
    }
    let inv = 1.0 - f32::from(fg.a()) / 255.0;
    let mix = |f_premul: u8, b: u8| {
        (f32::from(f_premul) + f32::from(b) * inv)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()),
        mix(fg.b(), bg.b()),
    )
}

#[cfg(test)]
pub(super) fn contrast_ratio(fg: Color32, bg: Color32) -> f32 {
    let fg = composite_over(fg, bg);
    let la = srgb_luminance(fg);
    let lb = srgb_luminance(bg);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;
    use std::collections::BTreeMap;

    fn polygon(points: &[(f64, f64)], curves: &[(&str, [DVec2; 2])]) -> PolygonPattern {
        PolygonPattern {
            points: points.iter().map(|&(x, y)| DVec2::new(x, y)).collect(),
            edges: (0..points.len()).map(|i| format!("e{i}")).collect(),
            subdivisions: 1,
            meshing: None,
            curves: curves.iter().map(|(n, c)| (n.to_string(), *c)).collect(),
            holes: vec![],
            lines: vec![],
            target_lengths: BTreeMap::new(),
            seam_allowances: BTreeMap::new(),
            notches: BTreeMap::new(),
            corner_treatments: Default::default(),
        }
    }

    #[test]
    fn straight_segments_report_exact_lengths_outside_the_piece() {
        let rect = polygon(&[(0., 0.), (0.4, 0.), (0.4, 0.6), (0., 0.6)], &[]);
        let labels = segment_labels(&rect);
        let lengths: Vec<f64> = labels.iter().map(|l| l.length_m).collect();
        assert_eq!(lengths, vec![0.4, 0.6, 0.4, 0.6]);
        let centre = DVec2::new(0.2, 0.3);
        for label in &labels {
            assert!((label.outward.length() - 1.).abs() < 1e-12);
            assert!((label.at - centre).dot(label.outward) > 0., "{label:?}");
        }
        assert_eq!(labels[0].at, DVec2::new(0.2, 0.));
        assert_eq!(authoring::m_to_mm(labels[1].length_m), 600.);
    }

    #[test]
    fn clockwise_outlines_still_label_outward() {
        let rect = polygon(&[(0., 0.), (0., 0.6), (0.4, 0.6), (0.4, 0.)], &[]);
        for label in segment_labels(&rect) {
            assert!(
                (label.at - DVec2::new(0.2, 0.3)).dot(label.outward) > 0.,
                "{label:?}"
            );
        }
    }

    #[test]
    fn curved_lengths_match_the_inspector_and_converge_to_the_true_arclength() {
        // A cubic hem bowing 0.075 m below the bottom edge.
        let c = [DVec2::new(0.3, 0.7), DVec2::new(0.1, 0.7)];
        let shape = polygon(&[(0., 0.), (0.4, 0.), (0.4, 0.6), (0., 0.6)], &[("e2", c)]);
        let labels = segment_labels(&shape);
        assert_eq!(
            labels[2].length_m,
            authoring::edge_length(&shape, "e2").unwrap()
        );
        // Reference arclength by dense uniform sampling of the same cubic.
        let p = [DVec2::new(0.4, 0.6), c[0], c[1], DVec2::new(0., 0.6)];
        let n = 200_000;
        let dense: f64 = (0..n)
            .map(|i| {
                let a = curves::cubic(p, i as f64 / n as f64);
                let b = curves::cubic(p, (i + 1) as f64 / n as f64);
                a.distance(b)
            })
            .sum();
        // Flattening at 0.25 mm chord error loses well under 0.1 mm of length here.
        assert!(
            (dense - labels[2].length_m).abs() < 1e-4,
            "{dense} vs {}",
            labels[2].length_m
        );
        assert!(labels[2].length_m > 0.4);
        // The midpoint label sits below the hem, away from the piece.
        assert!(labels[2].outward.y > 0.9);
    }

    #[test]
    fn labels_wait_for_room_along_their_segment() {
        // A 145.6 mm neckline at 184 px/m is 26.8 px long: a 48 px label does not fit.
        assert!(!label_fits(0.1456, 184., 48.));
        // Zoomed in to 600 px/m the same segment is 87 px long and gets its label.
        assert!(label_fits(0.1456, 600., 48.));
        assert!(!label_fits(f64::NAN, 600., 48.));
    }

    #[test]
    fn the_grid_keeps_10_50_100_mm_while_they_fit_and_coarsens_when_zoomed_out() {
        // 1000 px/m: 10 mm lines are 10 px apart, so all three metric levels show.
        assert_eq!(grid_levels(1000.), vec![0.01, 0.05, 0.1]);
        // 200 px/m: 10 mm would be 2 px apart and gives way.
        assert_eq!(grid_levels(200.), vec![0.05, 0.1, 0.5]);
        // The board's widest zoom still has a grid.
        assert_eq!(grid_levels(40.), vec![0.5, 1.]);
        for scale in [40., 120., 400., 2400.] {
            let levels = grid_levels(scale);
            assert!(!levels.is_empty() && levels.len() <= 3);
            for step in &levels {
                assert!(step * f64::from(scale) >= GRID_MIN_PX, "{scale}: {step}");
            }
            for pair in levels.windows(2) {
                let ratio = pair[1] / pair[0];
                assert!((ratio - ratio.round()).abs() < 1e-9, "{levels:?}");
            }
        }
    }

    #[test]
    fn grid_lines_take_the_tier_of_the_coarsest_level_through_them() {
        let levels = [0.01, 0.05, 0.1];
        // Every 100 mm is major, every 50 mm mid, the rest fine, on both sides of zero.
        for (k, tier) in [(0, 2), (10, 2), (-20, 2), (5, 1), (-15, 1), (3, 0), (-7, 0)] {
            assert_eq!(grid_tier(k, &levels), tier, "line {k}");
        }
        // Zoomed out to two levels, the coarser one still reads as major.
        assert_eq!(grid_tier(2, &[0.5, 1.]), 2);
        assert_eq!(grid_tier(1, &[0.5, 1.]), 1);
    }

    #[test]
    fn graphite_is_the_default_board_and_paper_loads_from_older_preferences() {
        let display = PatternDisplay::default();
        assert!(!display.paper);
        assert_eq!(display.colors().background, GRAPHITE);
        // Files saved with the light sheet on open on Paper.
        let old: PatternDisplay = serde_json::from_str(r#"{"white_sheet": true}"#).unwrap();
        assert!(old.paper);
        assert_eq!(old.colors().background, PAPER);
        let saved = serde_json::to_string(&old).unwrap();
        assert!(saved.contains(r#""white_sheet":true"#), "{saved}");
        // Pieces are translucent on both surfaces, never a flat opaque fill.
        for paper in [false, true] {
            let colors = PatternDisplay { paper, ..display }.colors();
            assert!(colors.piece.a() < 255 && colors.selected.a() < 255);
            assert_eq!(colors.silhouette.a(), 255);
        }
    }

    #[test]
    fn the_cut_label_reads_like_a_cutting_list_in_both_languages() {
        let cut = |right, left| CutInfo {
            right,
            left,
            ..Default::default()
        };
        assert_eq!(
            cut_label(Language::English, &cut(1, 0), true),
            "Cut ×1 · On fold"
        );
        assert_eq!(
            cut_label(Language::Spanish, &cut(1, 0), true),
            "Cortar ×1 · Al doblez"
        );
        assert_eq!(cut_label(Language::Spanish, &cut(2, 0), false), "Cortar ×2");
        assert_eq!(
            cut_label(Language::English, &cut(1, 1), false),
            "Cut ×2 · Mirrored pair"
        );
        assert_eq!(
            cut_label(Language::Spanish, &cut(1, 1), false),
            "Cortar ×2 · Par simétrico"
        );
        assert_eq!(
            cut_label(Language::English, &cut(2, 1), false),
            "Cut ×3 · 2 + 1 mirrored"
        );
        assert_eq!(
            cut_label(Language::Spanish, &cut(0, 1), false),
            "Cortar ×1 · En espejo"
        );
        assert_eq!(
            cut_label(Language::Chinese, &cut(1, 0), true),
            "裁剪 ×1 · 对折裁剪"
        );
        assert_eq!(
            cut_label(Language::Chinese, &cut(1, 1), false),
            "裁剪 ×2 · 镜像对"
        );
        assert_eq!(
            cut_label(Language::Chinese, &cut(0, 1), false),
            "裁剪 ×1 · 镜像"
        );
        assert_eq!(
            cut_label(Language::Chinese, &cut(2, 1), false),
            "裁剪 ×3 · 2 + 1 镜像"
        );
    }

    /// Whether the segment `p`–`q` passes through the box centred on `c` with half sizes `h`.
    fn crosses_box(p: DVec2, q: DVec2, c: DVec2, h: DVec2) -> bool {
        (0..=400).any(|i| {
            let s = p.lerp(q, f64::from(i) / 400.) - c;
            s.x.abs() < h.x && s.y.abs() < h.y
        })
    }

    #[test]
    fn the_label_and_the_grain_line_never_cross() {
        let size = DVec2::new(90., 30.);
        let half = size * 0.5;
        let centre = DVec2::new(400., 300.);
        // An upright grain line passes behind the label, broken into two equal halves.
        let upright = [DVec2::new(400., 180.), DVec2::new(400., 420.)];
        let layout = label_layout(centre, Some(upright), size);
        assert_eq!(layout.centre, centre);
        assert_eq!(layout.grain.len(), 2);
        let lengths: Vec<f64> = layout.grain.iter().map(|[p, q]| p.distance(*q)).collect();
        assert!((lengths[0] - lengths[1]).abs() < 1e-9, "{lengths:?}");
        assert_eq!(layout.grain[0][0], upright[0]);
        assert_eq!(layout.grain[1][1], upright[1]);
        // Tilted, level and short lines: in every case nothing crosses the label box.
        for degrees in [0., 20., 45., 70., 90., 110., 135., 180.] {
            for length in [40., 120., 400.] {
                let d = authoring::rotate_2d(DVec2::X, degrees) * length * 0.5;
                let grain = [centre - d, centre + d];
                let layout = label_layout(centre, Some(grain), size);
                for [p, q] in &layout.grain {
                    assert!(
                        !crosses_box(*p, *q, layout.centre, half),
                        "{degrees}° × {length}: {layout:?}"
                    );
                }
                // The line itself never moves: it stays centred on the piece.
                let first = layout.grain.first().unwrap();
                let last = layout.grain.last().unwrap();
                assert_eq!([first[0], last[1]], grain);
            }
        }
        // A level line keeps its whole length and lifts the label above it.
        let level = [DVec2::new(300., 300.), DVec2::new(500., 300.)];
        let layout = label_layout(centre, Some(level), size);
        assert_eq!(layout.grain, vec![level]);
        assert!(layout.centre.y < centre.y);
        // Without a grain line the label sits in the middle.
        assert_eq!(label_layout(centre, None, size).centre, centre);
    }

    #[test]
    fn labels_fit_the_outline_width_at_their_height_not_the_bounding_box() {
        // A T shape: 300 px across the sleeves, 100 px across the body.
        let tee = [
            (0., 0.),
            (300., 0.),
            (300., 50.),
            (200., 50.),
            (200., 200.),
            (100., 200.),
            (100., 50.),
            (0., 50.),
        ]
        .map(|(x, y)| DVec2::new(x, y));
        assert_eq!(level_span(&tee, DVec2::new(150., 25.)), Some(300.));
        assert_eq!(level_span(&tee, DVec2::new(150., 120.)), Some(100.));
        // Beside the body, under a sleeve: outside the piece.
        assert_eq!(level_span(&tee, DVec2::new(40., 120.)), None);
    }

    #[test]
    fn seam_colours_follow_seam_order_and_stay_clear_of_the_selection_fuchsia() {
        // Hue distance in RGB, a rough but monotone stand-in for perceived difference.
        let far = |a: Color32, b: Color32| {
            let d = |x: u8, y: u8| (f64::from(x) - f64::from(y)).powi(2);
            (d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())).sqrt()
        };
        for paper in [false, true] {
            for index in 0..14 {
                let tone = seam_tone(index, paper);
                assert_eq!(
                    tone,
                    seam_tone(index + 7, paper),
                    "the palette repeats every 7"
                );
                assert!(
                    far(tone, FUCHSIA) > 90.,
                    "{index} too close to the selection"
                );
                assert!(
                    far(tone, FUCHSIA_INK) > 90.,
                    "{index} too close to the selection"
                );
                assert!(
                    far(tone, FUCHSIA_PAPER) > 90.,
                    "{index} too close to the Paper selection"
                );
            }
            let first: Vec<_> = (0..7).map(|i| seam_tone(i, paper)).collect();
            for (i, a) in first.iter().enumerate() {
                for b in &first[i + 1..] {
                    assert_ne!(a, b);
                }
            }
        }
        assert_ne!(seam_tone(0, false), seam_tone(0, true));
    }

    #[test]
    fn seams_are_flagged_past_a_millimetre_unless_eased() {
        assert!(!seam_mismatched((0.3555, 0.3557), false));
        assert!(seam_mismatched((0.1328, 0.1392), false));
        assert!(!seam_mismatched((0.1328, 0.1392), true));
        assert!(seam_mismatched((0.2520, 0.2445), false));
    }

    #[test]
    fn staggered_labels_never_overlap_and_prefer_their_first_place() {
        let at = |x: f64, y: f64| [DVec2::new(x, y), DVec2::new(x + 40., y + 15.)];
        let chip = [at(100., 100.)];
        let labels = vec![
            // Free: takes its first choice.
            vec![at(0., 0.), at(0., 30.)],
            // Its first choice is the first label's place, its second is free.
            vec![at(10., 5.), at(10., 40.)],
            // Every choice is taken by the chip or a label: left out.
            vec![at(100., 100.), at(20., 10.)],
            // Under the chip at first, then free.
            vec![at(110., 105.), at(200., 0.)],
        ];
        let picks = stagger(&chip, &labels);
        assert_eq!(picks, vec![Some(0), Some(1), None, Some(1)]);
        let placed: Vec<[DVec2; 2]> = picks
            .iter()
            .zip(&labels)
            .filter_map(|(p, c)| p.map(|i| c[i]))
            .chain(chip)
            .collect();
        for (i, a) in placed.iter().enumerate() {
            for b in &placed[i + 1..] {
                let overlap =
                    a[0].x < b[1].x && b[0].x < a[1].x && a[0].y < b[1].y && b[0].y < a[1].y;
                assert!(!overlap, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn the_panel_status_and_cut_badges_read_in_both_languages() {
        assert_eq!(sew_status(Language::English, 0), "Ready to sew");
        assert_eq!(sew_status(Language::Spanish, 0), "Listo para coser");
        assert_eq!(sew_status(Language::English, 2), "2 seams differ in length");
        assert_eq!(
            sew_status(Language::Spanish, 2),
            "2 costuras con diferencia de largo"
        );
        assert_eq!(
            sew_status(Language::Spanish, 1),
            "1 costura con diferencia de largo"
        );
        assert_eq!(sew_status(Language::Chinese, 0), "可以缝合");
        assert_eq!(sew_status(Language::Chinese, 2), "2 条缝线长度不一致");
        assert_eq!(delta_text(0.0064), "+6.4");
        assert_eq!(delta_text(-0.0075), "\u{2212}7.5");
        let cut = |right, left| CutInfo {
            right,
            left,
            ..Default::default()
        };
        assert_eq!(
            cut_badge(Language::English, &cut(1, 0), true),
            ("×1".into(), Some("On fold"))
        );
        assert_eq!(
            cut_badge(Language::Spanish, &cut(1, 1), false),
            ("×2".into(), Some("Par"))
        );
        assert_eq!(
            cut_badge(Language::English, &cut(2, 0), false),
            ("×2".into(), None)
        );
        assert_eq!(
            cut_badge(Language::Chinese, &cut(1, 0), true),
            ("×1".into(), Some("对折裁剪"))
        );
        assert_eq!(
            cut_badge(Language::Chinese, &cut(1, 1), false),
            ("×2".into(), Some("成对"))
        );
        assert_eq!(
            cut_badge(Language::Chinese, &cut(0, 1), false),
            ("×1".into(), Some("镜像"))
        );
    }

    #[test]
    fn thumbnails_keep_the_outline_proportions_inside_their_frame() {
        let outline = [(0., 0.), (0.2, 0.), (0.2, 0.6), (0., 0.6)].map(|(x, y)| DVec2::new(x, y));
        let frame = [DVec2::new(10., 10.), DVec2::new(34., 40.)];
        let thumb = thumbnail(&outline, frame);
        let (lo, hi) = authoring::arrange2d::bounds(&thumb).unwrap();
        // A tall piece fills the frame's height, is centred across and stays 1:3.
        assert!((lo.y - 10.).abs() < 1e-9 && (hi.y - 40.).abs() < 1e-9);
        assert!(((hi.x - lo.x) * 3. - (hi.y - lo.y)).abs() < 1e-9);
        assert!(((lo.x + hi.x) * 0.5 - 22.).abs() < 1e-9);
        assert!(thumbnail(&[DVec2::ZERO, DVec2::ZERO], frame).is_empty());
    }

    #[test]
    fn malformed_outlines_yield_no_labels() {
        let mut bad = polygon(&[(0., 0.), (0.4, 0.), (0.4, 0.6)], &[]);
        bad.edges.pop();
        assert!(segment_labels(&bad).is_empty());
    }

    #[test]
    fn silhouette_sits_fixed_at_the_board_origin() {
        let surface = SurfaceMesh {
            vertices: vec![
                DVec3::new(-0.2, 1.7, 0.1),
                DVec3::new(0.2, 1.0, -0.1),
                DVec3::new(0., 0., 0.),
            ],
            triangles: vec![[0, 1, 2]],
        };
        let uv = silhouette_uv(&surface);
        assert_eq!(uv[0], DVec2::new(-0.2, 0.));
        assert!((uv[1] - DVec2::new(0.2, 0.7)).length() < 1e-12);
        assert!((uv[2].y - 1.7).abs() < 1e-12);
    }

    fn degrees_of(d: DVec2) -> f64 {
        d.y.atan2(d.x).to_degrees().rem_euclid(360.)
    }

    fn angle_gap(a: f64, b: f64) -> f64 {
        let gap = (a - b).rem_euclid(360.);
        gap.min(360. - gap)
    }

    /// The board's grain line runs along the piece's grain turned by its 2D rotation, to a
    /// hundredth of a degree, through the middle of the piece wherever it sits on the board.
    #[test]
    fn the_board_grain_line_follows_the_grain_and_the_piece_rotation() {
        let outline = [
            DVec2::new(0., 0.),
            DVec2::new(0.3, 0.),
            DVec2::new(0.35, 0.5),
            DVec2::new(-0.05, 0.5),
        ];
        let centre = DVec2::new(0.15, 0.25);
        let origin = DVec2::new(1.2, -0.4);
        for grain in [0., 45., 90., -30., 137.5] {
            for rotation in [0., 15., 90., -72.25, 180.] {
                let [a, b] = board_grain_line(&outline, grain, origin, rotation).unwrap();
                let gap = angle_gap(degrees_of(b - a), grain + rotation);
                assert!(
                    gap < 0.01,
                    "grain {grain}, rotation {rotation}: off by {gap}°"
                );
                let middle = (a + b) * 0.5;
                let expected = origin + authoring::rotate_2d(centre, rotation);
                assert!(middle.distance(expected) < 1e-12, "{middle} vs {expected}");
            }
        }
        // 60 % of the outline's extent along the grain: vertical grain on a 0.5 m tall piece.
        let [a, b] = board_grain_line(&outline, 90., DVec2::ZERO, 0.).unwrap();
        assert!((a.distance(b) - 0.3).abs() < 1e-12);
        // It is the line the DXF export writes, in the board frame.
        assert_eq!(
            board_grain_line(&outline, 30., DVec2::ZERO, 0.).unwrap(),
            markings::grain_line(&outline, 30.)
        );
        assert!(board_grain_line(&outline[..2], 0., DVec2::ZERO, 0.).is_none());
        assert!(board_grain_line(&outline, f64::NAN, DVec2::ZERO, 0.).is_none());
    }

    #[test]
    fn grain_arrowheads_point_out_from_both_ends() {
        let (a, b) = (DVec2::new(10., 10.), DVec2::new(110., 10.));
        let [head, tail] = grain_arrowheads(a, b, 7.);
        assert_eq!(head[1], b);
        assert_eq!(tail[1], a);
        for (tip, barbs, back) in [(b, [head[0], head[2]], -1.), (a, [tail[0], tail[2]], 1.)] {
            for barb in barbs {
                let d = barb - tip;
                assert!((d.length() - 7.).abs() < 1e-9);
                // Swept back along the line, 25° off it, one barb on each side.
                assert!(d.x * back > 0.);
                let off = angle_gap(degrees_of(d), degrees_of(DVec2::new(back, 0.)));
                assert!((off - 25.).abs() < 1e-9, "{off}");
            }
            assert!((barbs[0].y - tip.y) * (barbs[1].y - tip.y) < 0.);
        }
    }

    #[test]
    fn body_levels_line_up_with_the_silhouette() {
        let surface = SurfaceMesh {
            vertices: vec![
                DVec3::new(-0.2, 1.7, 0.1),
                DVec3::new(0.2, 1.0, -0.1),
                DVec3::new(0., 0., 0.),
            ],
            triangles: vec![[0, 1, 2]],
        };
        let heights = [1.25, 1.05, 0.9];
        // The head top is v = 0: a level at height y sits at v = top - y.
        let levels = silhouette_levels(&surface, heights);
        for (v, y) in levels.iter().zip(heights) {
            assert!((v - (1.7 - y)).abs() < 1e-12);
        }
        let uv = silhouette_uv(&surface);
        assert!((levels[0] - (uv[1].y - (heights[0] - 1.0))).abs() < 1e-12);
        // Bust above waist above hip on the body: increasing v down the board.
        assert!(levels[0] < levels[1] && levels[1] < levels[2]);
    }

    #[test]
    fn the_fold_mark_points_at_the_fold_from_inside_the_piece() {
        let (a, b) = (DVec2::new(100., 300.), DVec2::new(100., 60.));
        for inside in [DVec2::new(180., 200.), DVec2::new(20., 200.)] {
            let mark = fold_mark(a, b, inside, FOLD_BRACKET_PX).unwrap();
            let side = (inside.x - a.x).signum();
            // Both arrow tips lie on the fold, at 30 % and 70 % of it.
            assert_eq!(mark.heads[0][0], a.lerp(b, 0.3));
            assert_eq!(mark.heads[1][0], a.lerp(b, 0.7));
            assert_eq!(mark.bracket[0], mark.heads[0][0]);
            assert_eq!(mark.bracket[3], mark.heads[1][0]);
            // The bar runs parallel to the fold, inside the piece, at the bracket depth.
            for p in &mark.bracket[1..3] {
                assert!(((p.x - a.x) * side - FOLD_BRACKET_PX).abs() < 1e-9);
            }
            // The arrowheads open inward, one barb on each side of the leg.
            for head in &mark.heads {
                assert!((head[1].x - a.x) * side > 0. && (head[2].x - a.x) * side > 0.);
                assert!((head[1].y - head[0].y) * (head[2].y - head[0].y) < 0.);
            }
            // The text sits between the fold and the bar, halfway along.
            assert!(((mark.text_at.x - a.x) * side - FOLD_BRACKET_PX * 0.5).abs() < 1e-9);
            assert!((mark.text_at.y - 180.).abs() < 1e-9);
        }
    }

    #[test]
    fn fold_text_stays_readable_and_short_folds_get_no_mark() {
        use std::f64::consts::FRAC_PI_2;
        let inside = DVec2::new(500., 500.);
        for (a, b) in [
            (DVec2::new(0., 0.), DVec2::new(200., 0.)),
            (DVec2::new(200., 0.), DVec2::new(0., 0.)),
            (DVec2::new(0., 300.), DVec2::new(0., 0.)),
            (DVec2::new(0., 0.), DVec2::new(0., 300.)),
            (DVec2::new(300., 0.), DVec2::new(0., 300.)),
        ] {
            let angle = fold_mark(a, b, inside, 18.).unwrap().text_angle;
            assert!(
                angle > -FRAC_PI_2 - 1e-12 && angle <= FRAC_PI_2 + 1e-12,
                "{angle}"
            );
        }
        // Both directions of a fold give the same text angle.
        let one = fold_mark(DVec2::ZERO, DVec2::new(200., 80.), inside, 18.).unwrap();
        let other = fold_mark(DVec2::new(200., 80.), DVec2::ZERO, inside, 18.).unwrap();
        assert!((one.text_angle - other.text_angle).abs() < 1e-12);
        assert!(fold_mark(DVec2::ZERO, DVec2::new(60., 0.), inside, 18.).is_none());
        assert!(fold_mark(DVec2::ZERO, DVec2::new(f64::NAN, 0.), inside, 18.).is_none());
        assert!(fold_mark(DVec2::ZERO, DVec2::new(200., 0.), inside, 0.).is_none());
    }

    #[test]
    fn clipped_segments_keep_to_the_board() {
        let rect = Rect::from_min_max(Pos2::new(0., 0.), Pos2::new(100., 50.));
        let [a, b] = clip_segment(rect, Pos2::new(-50., 20.), Pos2::new(150., 20.)).unwrap();
        assert_eq!((a, b), (Pos2::new(0., 20.), Pos2::new(100., 20.)));
        // Inside already: unchanged.
        let inside = [Pos2::new(10., 10.), Pos2::new(90., 40.)];
        assert_eq!(clip_segment(rect, inside[0], inside[1]), Some(inside));
        // A slanted line is cut where it crosses the edges, still on the line.
        let [a, b] = clip_segment(rect, Pos2::new(-10., -10.), Pos2::new(60., 60.)).unwrap();
        assert!(a.distance(Pos2::new(0., 0.)) < 1e-4 && b.distance(Pos2::new(50., 50.)) < 1e-4);
        assert!(clip_segment(rect, Pos2::new(-10., 60.), Pos2::new(200., 60.)).is_none());
        assert!(clip_segment(rect, Pos2::new(120., -10.), Pos2::new(130., 80.)).is_none());
    }

    #[test]
    fn print_tiles_cover_the_pieces_with_printable_areas_of_the_paper() {
        let (lo, hi) = (DVec2::new(-0.2, 0.1), DVec2::new(0.6, 0.7));
        let grid = tile_grid(lo, hi, TilePaper::A4, false).unwrap();
        // A4 portrait less a 10 mm margin all round: 190 × 277 mm per page.
        assert!((grid.tile - DVec2::new(0.19, 0.277)).abs().max_element() < 1e-12);
        assert_eq!((grid.columns, grid.rows), (5, 3));
        assert_eq!(grid.origin, lo);
        assert!((grid.margin - 0.01).abs() < 1e-12);
        // The pages butt together and cover the extent, with less than a page to spare.
        let [first, _] = grid.page(0, 0);
        let [_, last] = grid.page(grid.rows - 1, grid.columns - 1);
        assert_eq!(first, lo);
        assert!(last.x >= hi.x && last.y >= hi.y);
        assert!(last.x - hi.x < grid.tile.x && last.y - hi.y < grid.tile.y);
        assert_eq!(grid.page(1, 2)[0], grid.page(0, 1)[1]);
        // Landscape swaps the page; an exact fit takes no extra page.
        let wide = tile_grid(lo, lo + DVec2::new(0.554, 0.19), TilePaper::A4, true).unwrap();
        assert!((wide.tile - DVec2::new(0.277, 0.19)).abs().max_element() < 1e-12);
        assert_eq!((wide.columns, wide.rows), (2, 1));
        // A0 holds what A4 tiles in fifteen pages on one.
        let a0 = tile_grid(lo, hi, TilePaper::A0, false).unwrap();
        assert_eq!((a0.columns, a0.rows), (1, 1));
        // Letter is narrower than A4 is tall: its own size, from the print's table.
        let letter = tile_grid(lo, hi, TilePaper::Letter, false).unwrap();
        assert!((letter.tile.x - 0.1959).abs() < 1e-12);
        assert!(tile_grid(lo, lo + DVec2::splat(100.), TilePaper::A4, false).is_none());
        assert!(tile_grid(lo, lo - DVec2::splat(0.1), TilePaper::A4, false).is_none());
        assert!(tile_grid(DVec2::NAN, hi, TilePaper::A4, false).is_none());
    }

    #[test]
    fn pages_are_named_by_row_letter_and_column_number() {
        assert_eq!(tile_name(0, 0), "A1");
        assert_eq!(tile_name(1, 0), "B1");
        assert_eq!(tile_name(0, 4), "A5");
        assert_eq!(tile_name(25, 9), "Z10");
        assert_eq!(tile_name(26, 0), "AA1");
        assert_eq!(tile_name(27, 1), "AB2");
        assert_eq!(tile_name(701, 0), "ZZ1");
        assert_eq!(tile_name(702, 0), "AAA1");
    }

    #[test]
    fn the_test_square_takes_the_first_free_corner_of_its_page() {
        let page = [DVec2::ZERO, DVec2::new(0.19, 0.277)];
        let side = TILE_TEST_SQUARE_M;
        // Nothing on the page: bottom right.
        let at = test_square_corner(page, side, 0.004, &[]).unwrap();
        assert!((at - DVec2::new(0.086, 0.173)).abs().max_element() < 1e-12);
        // A piece over the bottom half: the top right corner instead.
        let piece = [DVec2::new(-0.1, 0.15), DVec2::new(0.3, 0.4)];
        let at = test_square_corner(page, side, 0.004, &[piece]).unwrap();
        assert!((at - DVec2::new(0.086, 0.004)).abs().max_element() < 1e-12);
        // Covered everywhere: bottom right still, as the print does.
        let all = [DVec2::splat(-1.), DVec2::splat(1.)];
        let at = test_square_corner(page, side, 0.004, &[all]).unwrap();
        assert!((at - DVec2::new(0.086, 0.173)).abs().max_element() < 1e-12);
        assert!(test_square_corner([DVec2::ZERO, DVec2::splat(0.05)], side, 0.004, &[]).is_none());
        // Only pages that hold a piece are used.
        assert!(page_used(page, &[piece]));
        assert!(!page_used(page, &[[DVec2::splat(0.5), DVec2::splat(0.6)]]));
    }

    #[test]
    fn older_preferences_load_with_the_print_tiles_off() {
        let old: PatternDisplay = serde_json::from_str(r#"{"names":true,"grid":false}"#).unwrap();
        assert!(!old.print_tiles);
        assert_eq!(old.print_paper, TilePaper::A4);
        assert!(!old.grid);
        let mut display = PatternDisplay {
            print_tiles: true,
            print_paper: TilePaper::A3,
            print_landscape: true,
            ..PatternDisplay::default()
        };
        let back: PatternDisplay =
            serde_json::from_str(&serde_json::to_string(&display).unwrap()).unwrap();
        assert_eq!(back, display);
        display.print_paper = TilePaper::Letter;
        assert!(
            serde_json::to_string(&display)
                .unwrap()
                .contains("\"letter\"")
        );
        for paper in TilePaper::ALL {
            assert!(paper.paper().size_mm().is_some(), "{}", paper.label());
        }
    }

    #[test]
    fn paper_and_graphite_maintain_contrast_for_silhouette_tiles_pieces_and_overlays() {
        for paper in [false, true] {
            let c = PatternDisplay {
                paper,
                ..PatternDisplay::default()
            }
            .colors();
            assert!(
                contrast_ratio(c.silhouette, c.background) >= 1.38,
                "paper={paper}: silhouette vs background ratio too faint: {}",
                contrast_ratio(c.silhouette, c.background)
            );
            // Piece composited over silhouette must remain visibly distinct from piece over empty board.
            let piece_over_bg = composite_over(c.piece, c.background);
            let piece_over_sil = composite_over(c.piece, c.silhouette);
            assert!(
                contrast_ratio(piece_over_bg, piece_over_sil) >= 1.12,
                "paper={paper}: silhouette disappears behind piece: {}",
                contrast_ratio(piece_over_bg, piece_over_sil)
            );

            // Key strokes & text on board background
            assert!(contrast_ratio(c.sew, c.background) >= 7.0);
            assert!(contrast_ratio(c.cut, c.background) >= 3.2);
            assert!(contrast_ratio(c.label, c.background) >= 7.0);
            assert!(contrast_ratio(c.muted, c.background) >= 4.5);
            assert!(contrast_ratio(c.selection, c.background) >= 4.5);
            assert!(contrast_ratio(c.locked_ink, c.background) >= 3.0);
            assert!(contrast_ratio(c.handle, c.background) >= 4.5);
            assert!(contrast_ratio(c.anchor, c.background) >= 4.0);
            assert!(contrast_ratio(c.freehand, c.background) >= 4.5);
            assert!(contrast_ratio(c.error, c.background) >= 4.5);
            assert!(contrast_ratio(c.rotate_handle, c.background) >= 4.5);
            assert!(contrast_ratio(c.seam_end, c.background) >= 4.5);
            assert!(contrast_ratio(c.snap_chip_ink, c.snap_chip_fill) >= 4.5);

            // Sew lines and labels stay legible over silhouette AND translucent piece too
            assert!(contrast_ratio(c.sew, c.silhouette) >= 6.0);
            assert!(contrast_ratio(c.label, piece_over_sil) >= 6.0);

            // Length pills & 1:1 print tiles
            let pill = composite_over(c.pill_fill, c.background);
            assert!(contrast_ratio(c.pill_text, pill) >= 7.0);
            assert!(contrast_ratio(c.sheet_mark, c.background) >= 4.5);
            assert!(contrast_ratio(c.sheet_line, c.background) >= 1.7);

            // Seam chips: numbered chip text vs seam tone
            for idx in 0..7 {
                let tone = seam_tone(idx, paper);
                assert!(
                    contrast_ratio(tone, c.background) >= 3.0,
                    "paper={paper} seam {idx}"
                );
                assert!(
                    contrast_ratio(chip_ink(paper), tone) >= 3.0,
                    "paper={paper} chip {idx}"
                );
            }
        }
    }
}
