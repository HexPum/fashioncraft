//! Screen-space boundary picking backed by the same named edges as the 2D board.
use super::{
    authoring_ui::{Tool, segment_distance},
    board::same_edge,
    gizmo::project_matrix,
    *,
};
use fashioncraft::garment::seam::{BoundaryRef, Side};

impl Atelier {
    pub(super) fn edge_interaction(&mut self, response: &egui::Response, rect: egui::Rect) {
        if self.sewing_canvas_confirm(response) {
            return;
        }
        if !matches!(self.authoring.tool, Tool::Edit | Tool::Sew) {
            return;
        }
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        let mut hits = vec![];
        let matrix = self.camera.matrix(rect.width() / rect.height());
        let project = |p| project_matrix(matrix, rect, p);
        let hit_radius = if self.authoring.tool == Tool::Sew && self.authoring.sewing.partial {
            super::board::SNAP_POINT_PX
        } else {
            9.
        };
        for panel in &self.scene.garment.panels {
            if !self.panel_shown_3d(&panel.id) {
                continue;
            }
            for (name, ids) in &panel.boundaries {
                for segment in ids.windows(2) {
                    let a = self.scene.state.x[segment[0]];
                    let b = self.scene.state.x[segment[1]];
                    let (Some(pa), Some(pb)) = (project(a), project(b)) else {
                        continue;
                    };
                    let distance = segment_distance(pointer, pa, pb);
                    if distance > hit_radius {
                        continue;
                    }
                    let v = pb - pa;
                    let t = ((pointer - pa).dot(v) / v.length_sq().max(1e-12)).clamp(0., 1.);
                    let wa = (matrix * a.as_vec3().extend(1.)).w;
                    let wb = (matrix * b.as_vec3().extend(1.)).w;
                    let t = (t / wb) / ((1. - t) / wa + t / wb);
                    let world = a.lerp(b, t as f64);
                    hits.push((distance, world, panel.id.clone(), name.clone()));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Check visibility along the candidate's own ray, so the click tolerance
        // does not accidentally reject silhouettes. Never pick through the body.
        for (_, world, panel, name) in hits {
            let Some(screen) = project(world) else {
                continue;
            };
            let (origin, dir) = self.camera.ray(screen, rect);
            let distance = world.distance(origin);
            let avatar_blocked = self.avatar_shown()
                && self
                    .scene
                    .collider
                    .occludes_ray(origin, dir, distance - 0.0001);
            if avatar_blocked {
                continue;
            }
            let cloth_blocked =
                self.scene
                    .garment
                    .mesh
                    .triangles
                    .iter()
                    .enumerate()
                    .any(|(face, t)| {
                        self.cloth_face_shown(face)
                            && picking::ray_triangle(
                                origin,
                                dir,
                                t.vertices.map(|i| self.scene.state.x[i]),
                            )
                            .is_some_and(|(d, _)| d < distance - 0.0001)
                    });
            if cloth_blocked {
                continue;
            }
            let edge = BoundaryRef {
                reversed: false,
                panel,
                side: Side::Top,
                edge: Some(name),
                range: [0., 1.],
            };
            self.authoring.hover.set(Some(edge.clone()));
            if response.clicked() {
                let t = self.boundary_parameter(&edge, rect, pointer, true);
                let shift_held = response.ctx.input(|i| i.modifiers.shift);
                self.pick_sewing_boundary(edge, t, pointer, shift_held);
            }
            return;
        }
        if response.clicked() && self.authoring.tool == Tool::Edit {
            let (origin, dir) = self.camera.ray(pointer, rect);
            let mut best = f64::INFINITY;
            let mut selected = None;
            for panel in &self.scene.garment.panels {
                if !self.panel_shown_3d(&panel.id) {
                    continue;
                }
                for tri in &self.scene.garment.mesh.triangles[panel.triangles.clone()] {
                    if let Some((d, _)) = picking::ray_triangle(
                        origin,
                        dir,
                        tri.vertices.map(|i| self.scene.state.x[i]),
                    ) && d < best
                    {
                        best = d;
                        selected = Some(panel.id.clone());
                    }
                }
            }
            if selected.is_some()
                && !(self.avatar_shown()
                    && self.scene.collider.occludes_ray(origin, dir, best - 0.0001))
            {
                self.cancel_preview();
                if let Some(id) = selected {
                    self.select_panel(id, response.ctx.input(|i| i.modifiers.shift));
                }
                self.authoring.edge = None;
            }
        }
    }
    /// Each piece's name at the middle of its cloth, over the 3D view.
    pub(super) fn paint_piece_names_3d(&self, ui: &egui::Ui, rect: egui::Rect) {
        if !self.prefs.garment_display.piece_names {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect);
        let matrix = self.camera.matrix(rect.width() / rect.height());
        for panel in &self.scene.garment.panels {
            if !self.panel_shown_3d(&panel.id) || panel.vertices.is_empty() {
                continue;
            }
            let x = &self.scene.state.x[panel.vertices.clone()];
            let middle = x.iter().sum::<glam::DVec3>() / x.len() as f64;
            let Some(at) = project_matrix(matrix, rect, middle) else {
                continue;
            };
            let name = self
                .project
                .template
                .panels
                .iter()
                .find(|p| p.id == panel.id)
                .map_or(panel.id.as_str(), |p| p.name.as_str());
            let galley = painter.layout_no_wrap(
                name.to_string(),
                egui::FontId::proportional(12.),
                Color32::WHITE,
            );
            let place = egui::Rect::from_center_size(at, galley.size()).expand2(egui::vec2(5., 2.));
            painter.rect_filled(place, 3., Color32::from_black_alpha(150));
            painter.galley(place.min + egui::vec2(5., 2.), galley, Color32::WHITE);
        }
    }

    pub(super) fn paint_edges_3d(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.painter().with_clip_rect(rect);
        let matrix = self.camera.matrix(rect.width() / rect.height());
        let project = |p| project_matrix(matrix, rect, p);
        let eye = self.camera.eye().as_dvec3();
        let avatar_shown = self.avatar_shown();
        let show = matches!(self.authoring.tool, Tool::Edit | Tool::Sew);
        let lines_shown = self.prefs.garment_display.internal_lines;
        let visible_boxes = std::cell::OnceCell::new();
        let ray_hits_box = |origin: glam::DVec3,
                            dir: glam::DVec3,
                            max_t: f64,
                            lo: glam::DVec3,
                            hi: glam::DVec3| {
            let mut tmin = 0.0_f64;
            let mut tmax = max_t;
            for k in 0..3 {
                let o = origin[k];
                let d = dir[k];
                if d.abs() < 1e-12 {
                    if o < lo[k] || o > hi[k] {
                        return false;
                    }
                } else {
                    let inv = 1.0 / d;
                    let mut t1 = (lo[k] - o) * inv;
                    let mut t2 = (hi[k] - o) * inv;
                    if t1 > t2 {
                        std::mem::swap(&mut t1, &mut t2);
                    }
                    tmin = tmin.max(t1);
                    tmax = tmax.min(t2);
                    if tmin > tmax {
                        return false;
                    }
                }
            }
            true
        };
        let shown_ids: std::collections::HashSet<&str> = self
            .scene
            .garment
            .panels
            .iter()
            .filter(|p| self.panel_shown_3d(&p.id) && !p.triangles.is_empty())
            .map(|p| p.id.as_str())
            .collect();
        let is_occluded = |panel_idx: usize, va: usize, vb: usize| -> bool {
            let mid = (self.scene.state.x[va] + self.scene.state.x[vb]) * 0.5;
            let delta = mid - eye;
            let dist = delta.length();
            if dist <= 1e-4 {
                return false;
            }
            let dir = delta / dist;
            if avatar_shown && self.scene.collider.occludes_ray(eye, dir, dist - 0.0015) {
                return true;
            }
            let boxes = visible_boxes.get_or_init(|| {
                self.scene
                    .garment
                    .panels
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| shown_ids.contains(p.id.as_str()))
                    .map(|(idx, p)| {
                        let (mut lo, mut hi) = (
                            glam::DVec3::splat(f64::INFINITY),
                            glam::DVec3::splat(f64::NEG_INFINITY),
                        );
                        for v in p.vertices.clone() {
                            let pt = self.scene.state.x[v];
                            lo = lo.min(pt);
                            hi = hi.max(pt);
                        }
                        (idx, lo, hi)
                    })
                    .collect::<Vec<_>>()
            });
            boxes.iter().any(|&(idx, lo, hi)| {
                let margin = if idx == panel_idx { 0.005 } else { 0.002 };
                if !ray_hits_box(eye, dir, dist - margin, lo, hi) {
                    return false;
                }
                self.scene.garment.mesh.triangles[self.scene.garment.panels[idx].triangles.clone()]
                    .iter()
                    .any(|tri| {
                        !tri.vertices.contains(&va)
                            && !tri.vertices.contains(&vb)
                            && picking::ray_triangle(
                                eye,
                                dir,
                                tri.vertices.map(|v| self.scene.state.x[v]),
                            )
                            .is_some_and(|(d, _)| d < dist - margin)
                    })
            })
        };
        for (panel_idx, panel) in self.scene.garment.panels.iter().enumerate() {
            if !self.panel_shown_3d(&panel.id) {
                continue;
            }
            let internal: std::collections::BTreeSet<&str> = self
                .project
                .template
                .panels
                .iter()
                .find(|p| p.id == panel.id)
                .and_then(|p| p.polygon.as_ref())
                .map(|poly| poly.lines.iter().map(|l| l.id.as_str()).collect())
                .unwrap_or_default();
            for (name, ids) in &panel.boundaries {
                let hidden_line = !lines_shown && internal.contains(name.as_str());
                let edge = BoundaryRef {
                    reversed: false,
                    panel: panel.id.clone(),
                    side: Side::Top,
                    edge: Some(name.clone()),
                    range: [0., 1.],
                };
                let active = self.seam_edge_highlighted(&edge);
                // The edge under the pointer, in either view, and the edges sewn to it.
                let hover = self.hover_touches(&edge);
                let endpoint = self.authoring.ends.iter().position(|e| same_edge(e, &edge));
                let selected = self.panel_selected(&panel.id);
                if (!show && !active && !selected) || (hidden_line && !active && endpoint.is_none())
                {
                    continue;
                }
                // Piece outlines stay a faint hairline on the garment; the chosen piece and
                // the edge under the pointer take the accent, sewing ends their pink.
                let accent = super::workspace::accent(ui.visuals());
                let color = if endpoint.is_some() {
                    Color32::from_rgb(248, 117, 188)
                } else if active || hover {
                    accent
                } else if selected {
                    accent.gamma_multiply(0.7)
                } else {
                    Color32::from_white_alpha(70)
                };
                let passive = !active && !hover && endpoint.is_none();
                for pair in ids.windows(2) {
                    if passive && is_occluded(panel_idx, pair[0], pair[1]) {
                        continue;
                    }
                    if let (Some(a), Some(b)) = (
                        project(self.scene.state.x[pair[0]]),
                        project(self.scene.state.x[pair[1]]),
                    ) {
                        painter.line_segment(
                            [a, b],
                            Stroke::new(
                                if active || hover || endpoint.is_some() {
                                    1.6
                                } else {
                                    0.8
                                },
                                color,
                            ),
                        );
                    }
                }
                if name == "edge_1"
                    && let Some(smoke) = &mut self.authoring_smoke
                {
                    let mid = ids[ids.len() / 2];
                    if let Some(p) = project(self.scene.state.x[mid]) {
                        smoke.target(&format!("edge3d_{}", panel.id), p);
                    }
                }
            }
        }
    }
}
