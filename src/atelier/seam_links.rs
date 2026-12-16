//! Sparse correspondence overlays. Geometry comes from material-space attachments.
use super::{board::same_edge, *};
use fashioncraft::garment::seam::{BoundaryCurve, BoundaryRef, StitchGuide};
use glam::{DVec2, DVec3};

/// A seam's colour: by its place in the garment's seam list, so the chip numbered `n` on the
/// board, the seam list and the 3D links agree (`board_display::seam_tone`). A seam not in the
/// list (a preview) takes a colour from its id. `paper` picks the tones that read on the Paper
/// board; panels and the 3D view use the Graphite ones.
pub(super) fn seam_color(
    seams: &[fashioncraft::garment::seam::SeamSpec],
    id: &str,
    paper: bool,
) -> Color32 {
    let index = seams.iter().position(|s| s.id == id).unwrap_or_else(|| {
        id.bytes()
            .fold(2166136261_u32, |h, b| (h ^ b as u32).wrapping_mul(16777619)) as usize
    });
    super::board_display::seam_tone(index, paper)
}

pub(super) fn display_boundary_in(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &fashioncraft::garment::CompiledGarment,
    edge: &BoundaryRef,
    reverse: bool,
) -> Option<BoundaryCurve> {
    let i = template.panels.iter().position(|p| p.id == edge.panel)?;
    let panel = &garment.panels[i];
    let ids = if let Some(name) = &edge.edge {
        panel.boundaries.get(name)?.clone()
    } else {
        template.panels[i].boundary_vertices(edge.side, panel.vertices.start)
    };
    BoundaryCurve::new(&garment.mesh, ids, edge.range, reverse ^ edge.reversed).ok()
}

impl Atelier {
    pub(super) fn display_boundary(
        &self,
        edge: &BoundaryRef,
        reverse: bool,
    ) -> Option<BoundaryCurve> {
        display_boundary_in(&self.project.template, &self.scene.garment, edge, reverse)
    }
    pub(super) fn paint_seam_links(&self, painter: &egui::Painter, rect: egui::Rect, in_3d: bool) {
        if self.authoring.replace {
            return;
        }
        let matrix = self.camera.matrix(rect.width() / rect.height());
        let point = |attachment: &[(usize, f64); 2]| -> Option<egui::Pos2> {
            if in_3d {
                // No link to a piece that is hidden or isolated away in 3D.
                let hidden = self
                    .scene
                    .garment
                    .panels
                    .iter()
                    .find(|p| p.vertices.contains(&attachment[0].0))
                    .is_some_and(|p| !self.panel_shown_3d(&p.id));
                if hidden {
                    return None;
                }
                let p: DVec3 = attachment
                    .iter()
                    .map(|(v, w)| self.scene.state.x[*v] * *w)
                    .sum();
                super::gizmo::project_matrix(matrix, rect, p)
            } else {
                let i = self
                    .scene
                    .garment
                    .panels
                    .iter()
                    .position(|p| p.vertices.contains(&attachment[0].0))?;
                let uv: DVec2 = attachment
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
        let draw = |guides: &[StitchGuide], color: Color32, selected: bool, label: &str| {
            for (i, guide) in guides.iter().enumerate() {
                if !selected && i != 0 && i != guides.len() / 2 && i + 1 != guides.len() {
                    continue;
                }
                let (Some(a), Some(b)) = (point(&guide[0]), point(&guide[1])) else {
                    continue;
                };
                // Only a handful of links, independent of mesh density. Endpoint dots
                // remain readable when an assembled seam's gap is nearly zero.
                let stroke = Stroke::new(
                    if selected { 1.3 } else { 0.8 },
                    color.gamma_multiply(if selected { 0.85 } else { 0.35 }),
                );
                // Bound overlay tessellation even when pieces are far apart.
                let spacing = (a.distance(b) / 32.).max(10.);
                painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 5., spacing - 5.));
                let direction = if a.distance(b) > 0.01 {
                    (b - a).normalized()
                } else {
                    Vec2::X
                };
                let tick = Vec2::new(-direction.y, direction.x) * 3.;
                // On the 3D garment an unchosen link is only its faint dashes.
                if !in_3d || selected {
                    for end in [a, b] {
                        painter.line_segment([end - tick, end + tick], Stroke::new(1.2, color));
                        painter.circle_filled(end, if selected { 2.5 } else { 1.8 }, color);
                    }
                }
                if selected && i == guides.len() / 2 {
                    let middle = a.lerp(b, 0.5);
                    let text = painter.layout_no_wrap(
                        label.into(),
                        egui::FontId::proportional(11.),
                        color,
                    );
                    let box_rect =
                        egui::Rect::from_center_size(middle, text.size() + Vec2::new(10., 6.));
                    let pill_fill = if !in_3d && self.prefs.pattern_display.paper {
                        Color32::from_rgb(0xFF, 0xFF, 0xFF)
                    } else {
                        Color32::from_rgba_unmultiplied(0x1F, 0x20, 0x23, 240)
                    };
                    painter.rect_filled(box_rect, 3., pill_fill);
                    painter.rect_stroke(
                        box_rect,
                        3.,
                        Stroke::new(1., color.gamma_multiply(0.55)),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(box_rect.min + Vec2::new(5., 3.), text, color);
                }
            }
        };
        for seam in &self.scene.garment.seams {
            let Some(spec) = self.project.template.seams.iter().find(|s| s.id == seam.id) else {
                continue;
            };
            let selected = if let Some(id) = &self.authoring.selection.seam {
                id == &spec.id
            } else {
                self.authoring
                    .edge
                    .as_ref()
                    .is_some_and(|e| spec.references().any(|r| same_edge(e, r)))
            };
            let hover = self
                .authoring
                .hover
                .edge()
                .is_some_and(|e| spec.references().any(|r| same_edge(e, r)));
            // On the board the chips pair the edges; the dashed guides are an option there,
            // and the chosen or hovered seam always shows them.
            let shown = if in_3d {
                self.seam_links
            } else {
                self.prefs.pattern_display.seam_lines
            };
            if shown || selected || hover {
                let label = i18n::seam_display_name(self.prefs.language, &seam.id);
                draw(
                    &seam.guides,
                    seam_color(
                        &self.project.template.seams,
                        &seam.id,
                        !in_3d && self.prefs.pattern_display.paper,
                    ),
                    selected || hover,
                    &label,
                );
            }
        }
        let sides = self.sewing_sides();
        if let (Some(a), Some(b)) = (
            self.sewing_curve(&sides[0], false),
            self.sewing_curve(&sides[1], self.authoring.reverse),
        ) {
            let spec = fashioncraft::garment::seam::SeamSpec {
                id: "preview".into(),
                a: sides[0][0].clone(),
                b: sides[1][0].clone(),
                a_tail: vec![],
                b_tail: vec![],
                reverse_b: false,
                stiffness: 1.,
                allow_ease: true,
                notches: self
                    .authoring
                    .sewing
                    .editing
                    .as_ref()
                    .and_then(|id| self.project.template.seams.iter().find(|s| &s.id == id))
                    .map_or_else(Vec::new, |s| s.notches.clone()),
            };
            let guides = fashioncraft::garment::seam::CompiledSeam::compile(&spec, a, b)
                .map_or_else(|_| Vec::new(), |s| s.guides);
            draw(
                &guides,
                Color32::from_rgb(248, 117, 188),
                true,
                i18n::tr_ui("Preview A ↔ B"),
            );
        }
    }
}
