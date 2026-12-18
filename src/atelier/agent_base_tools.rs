//! What the base tools (`fashioncraft::agent_base`) do in the window: the generic edit, the cm
//! equivalents of the mouse tools, the form windows as structured tools, the exact detail
//! engines and the garment check. Like the first tools they run on the interface thread
//! through the same commands as the menus, so every pattern change is undoable.
use super::agent_hub::Pending;
use super::*;
use fashioncraft::agent::{Content, ToolResult};
use fashioncraft::agent_build::{self, Build, Lay};
use fashioncraft::authoring::Command;
use fashioncraft::{agent_base, agent_check, agent_edit, agent_ops};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A base tool that finishes over later frames.
pub(super) enum BasePending {
    /// The avatar moves into a new pose while the cloth simulates along, until done.
    Pose { started: Instant },
    /// The cloth is pulled until `until`, then let go.
    Grab { until: Instant, seconds: f64 },
    /// The fabric fit runs on its own thread.
    Fit {
        thread: std::thread::JoinHandle<Result<fashioncraft::fabric_kit::FitReport, String>>,
        name: String,
        pieces: Vec<String>,
        /// What was measured, for the fabric's provenance.
        measurements: Box<fashioncraft::fabric_kit::Measurements>,
    },
    /// A picture of the 3D view once the camera has moved: frames waited, and the text that
    /// goes with it.
    Shot { frames: u32, text: String },
}

fn cm(m: f64) -> f64 {
    agent_ops::cm(m)
}

fn triple(v: Option<&Value>) -> Option<DVec3> {
    let v = v?;
    Some(
        DVec3::new(
            v.get(0)?.as_f64()?,
            v.get(1)?.as_f64()?,
            v.get(2)?.as_f64()?,
        ) / 100.,
    )
}

fn pair(v: Option<&Value>) -> Option<DVec2> {
    let v = v?;
    Some(DVec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?) / 100.)
}

fn number(args: &Value, key: &str) -> Option<f64> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}

fn command_target_panels(command: &Command) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |id: &str| {
        if !out.iter().any(|existing| existing == id) {
            out.push(id.to_owned());
        }
    };
    match command {
        Command::InternalPolygon { panel, .. }
        | Command::InternalLine { panel, .. }
        | Command::InternalShape { panel, .. }
        | Command::RemoveLine { panel, .. }
        | Command::ConvertToHole { panel, .. }
        | Command::ConvertToInternalShape { panel, .. }
        | Command::Place { panel, .. }
        | Command::Arrange { panel, .. }
        | Command::Shape { panel, .. }
        | Command::Dimensions { panel, .. }
        | Command::Anchor { panel, .. }
        | Command::MovePoints { panel, .. }
        | Command::Nudge { panel, .. }
        | Command::ScalePanel { panel, .. }
        | Command::SetLength { panel, .. }
        | Command::OffsetAsLines { panel, .. }
        | Command::PerpendicularLine { panel, .. }
        | Command::AddPleats { panel, .. }
        | Command::Ruffle { panel, .. } => push(panel),
        Command::PlaceGroup { panels, .. } => {
            for panel in panels {
                push(panel);
            }
        }
        Command::ClonePanelAsShape { target, .. } => push(target),
        _ => {}
    }
    out
}

impl Atelier {
    /// Starts base tool `name`, as `begin_tool` does for the first ones.
    pub(super) fn begin_base_tool(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        args: &Value,
    ) -> Result<ToolResult, Pending> {
        if let Some(answer) = agent_base::answer_without_window(name, args) {
            return Ok(answer);
        }
        let result = match name {
            "project_notes" => self.agent_project_notes(args),
            "edit" => self.agent_generic_edit(args),
            "transform_piece" => self.agent_transform(args),
            "bend_segment" => agent_build::bend_segment(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "add_internal_line" => agent_build::internal_line(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "add_buttons" => {
                agent_build::buttons(&self.project.template, args).and_then(|b| self.apply_build(b))
            }
            "add_trim" => agent_build::add_trim(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "place_graphic" => self.agent_place_graphic(args),
            "attach_prop_3d" => self.agent_attach_prop(args),
            "add_detail" => self.ready().and_then(|()| {
                agent_build::add_detail(&self.project.template, args)
                    .and_then(|b| self.apply_build(b))
            }),
            "style_line" => self.agent_style_line(args),
            "set_pose" => {
                let name = args.get("pose").and_then(Value::as_str).unwrap_or("");
                match fashioncraft::avatar_rig::preset(name) {
                    None => Err(format!(
                        "No pose '{name}'. They are: {}",
                        fashioncraft::avatar_rig::PRESETS.join(", ")
                    )),
                    Some(preset) => match self.current_pose() {
                        Err(e) => Err(e),
                        Ok(mut pose) => {
                            pose.pose = preset;
                            match self.agent_apply_pose(pose) {
                                Ok(Some(pending)) => return Err(pending),
                                Ok(None) => Ok(ToolResult::text(format!(
                                    "Posed '{name}'. The drape restarts from the arrangement: \
                                     simulate again."
                                ))),
                                Err(e) => Err(e),
                            }
                        }
                    },
                }
            }
            "set_sleeve" => self.ready().and_then(|()| {
                if self.project.avatar_removed {
                    return Err("A sleeve is set on the avatar's arm: there is no avatar".into());
                }
                let (_, arms) = self.avatar_blouse_values()?;
                let body = self.scene.collider.surface.vertices.clone();
                agent_build::set_sleeve(&self.project.template, args, arms, Some(&body))
                    .and_then(|b| self.apply_build(b))
            }),
            "pin" => self.agent_pin(args),
            "grab" => match self.agent_grab(args) {
                Ok(pending) => return Err(pending),
                Err(e) => Err(e),
            },
            "trace_on_body" => self.agent_trace(args),
            "simulation_settings" => self.agent_simulation_settings(args),
            "camera" => match self.agent_camera(ctx, args) {
                Ok(Some(pending)) => return Err(pending),
                Ok(None) => Ok(ToolResult::json(&self.camera_json())),
                Err(e) => Err(e),
            },
            "render_settings" => self.agent_render_settings(args),
            "avatar_maker" => self.agent_avatar_maker(args),
            "pose_joints" => self.agent_pose_joints(args),
            "measure_fabric" => match self.agent_measure_fabric(args) {
                Ok(pending) => return Err(pending),
                Err(e) => Err(e),
            },
            "points_of_measure" => self.agent_points_of_measure(args),
            "measure" => self.agent_measure(args),
            "check_garment" => {
                let full = self.garment_check();
                let report = if args.get("details").and_then(Value::as_bool) == Some(true) {
                    full
                } else {
                    agent_check::brief(&full)
                };
                match args.get("view").and_then(Value::as_str) {
                    Some(view) => match self.turn_to(ctx, view) {
                        Ok(()) => {
                            return Err(Pending::Base(BasePending::Shot {
                                frames: 0,
                                text: report.to_string(),
                            }));
                        }
                        Err(e) => Err(e),
                    },
                    None => Ok(ToolResult::json(&report)),
                }
            }
            other => Err(format!("unknown tool '{other}'")),
        };
        Ok(result.unwrap_or_else(ToolResult::error))
    }

    /// Finishes a base tool started in an earlier frame, or None while it still waits.
    pub(super) fn continue_base_tool(
        &mut self,
        ctx: &egui::Context,
        pending: &mut BasePending,
    ) -> Option<ToolResult> {
        match pending {
            BasePending::Pose { started } => {
                let moving = self.authoring.pose.transition_running();
                if moving && started.elapsed() < Duration::from_secs(180) {
                    ctx.request_repaint();
                    return None;
                }
                if self.playing {
                    self.invoke_command(commands::CommandId::ToggleSimulation, ctx);
                }
                let mut text = if moving {
                    "The avatar is still moving into the pose after 3 minutes; it goes on when you \
                     simulate."
                        .to_owned()
                } else {
                    "Posed: the avatar moved into the pose gradually and the drape followed it."
                        .to_owned()
                };
                if let Some(problem) = self.blocker() {
                    text.push_str(&format!(
                        " But cloth now starts inside other cloth or the body ({problem}): move \
                         that piece clear or reset the arrangement before anything else."
                    ));
                }
                Some(ToolResult::text(text))
            }
            BasePending::Grab { until, seconds } => {
                if Instant::now() < *until && self.playing && self.grab.is_some() {
                    ctx.request_repaint();
                    return None;
                }
                self.grab = None;
                if self.playing {
                    self.invoke_command(commands::CommandId::ToggleSimulation, ctx);
                }
                let summary = self.scene_summary();
                Some(ToolResult::json(&json!({
                    "pulled_for_seconds": seconds,
                    "let_go": true,
                    "seams": summary["seams"],
                    "warnings": summary["warnings"],
                    "status": self.status,
                })))
            }
            BasePending::Fit { thread, .. } if !thread.is_finished() => None,
            BasePending::Fit { .. } => {
                let BasePending::Fit {
                    thread,
                    name,
                    pieces,
                    measurements,
                } = std::mem::replace(
                    pending,
                    BasePending::Shot {
                        frames: 0,
                        text: String::new(),
                    },
                )
                else {
                    return None;
                };
                Some(
                    match thread.join() {
                        Ok(Ok(report)) => {
                            self.use_measured_fabric(&name, &pieces, &measurements, report)
                        }
                        Ok(Err(e)) => Err(format!("The fit failed: {e}")),
                        Err(_) => Err("The fit stopped unexpectedly".into()),
                    }
                    .unwrap_or_else(ToolResult::error),
                )
            }
            BasePending::Shot { frames, text } => {
                // Let the view take the new camera first (a framing waits for a frame).
                *frames += 1;
                ctx.request_repaint();
                if *frames < 3 {
                    return None;
                }
                // Drawn for the purpose, so the window may be minimised or covered.
                let mut result = self.view_picture(ctx).unwrap_or_else(ToolResult::error);
                if !text.is_empty() {
                    result
                        .content
                        .insert(0, Content::Text { text: text.clone() });
                }
                Some(result)
            }
        }
    }

    /// scene_summary: whole the first time in a conversation (or with full: true), then only
    /// what changed since the last one, which keeps every request of a long job short.
    pub(super) fn agent_scene_summary(&mut self, ctx: &egui::Context, args: &Value) -> Value {
        let mut answer = self.scene_summary_diffed(ctx, args);
        if args.get("lists").and_then(Value::as_bool) == Some(true) {
            answer["lists"] = json!({
                "arrangement_points": self.arrangement_anchor_ids(),
                "library_presets": fashioncraft::agent::avatar_preset_ids(),
                "pose_presets": fashioncraft::avatar_rig::PRESETS,
                "fabric_presets": fashioncraft::fabrics::PRESETS
                    .iter()
                    .map(|p| json!({"id": p.id, "name": p.name}))
                    .collect::<Vec<_>>(),
            });
        }
        answer
    }

    /// The warnings a simulation's result carries: not the open seams (its seams list has
    /// them), nor the note that a seam allowed to ease has no gathering model (ease there is
    /// meant).
    pub(super) fn simulate_warnings(&self, summary: &Value) -> Vec<Value> {
        let eased: Vec<&str> = self
            .project
            .template
            .seams
            .iter()
            .filter(|s| s.allow_ease)
            .map(|s| s.id.as_str())
            .collect();
        summary["warnings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|w| {
                let w = w.as_str().unwrap_or_default();
                !(w.starts_with("Seam ") && w.contains(" open after simulating"))
                    && !(w.contains("no physical gathering model")
                        && eased.iter().any(|id| w.starts_with(&format!("{id}:"))))
            })
            .cloned()
            .collect()
    }

    fn scene_summary_diffed(&mut self, ctx: &egui::Context, args: &Value) -> Value {
        let now = self.scene_summary();
        let id = egui::Id::new("agent.last_scene_summary");
        let epoch = fashioncraft::assistant::conversation_epoch();
        let last: Option<(u64, Value)> = ctx.data(|d| d.get_temp(id));
        ctx.data_mut(|d| d.insert_temp(id, (epoch, now.clone())));
        let full = args.get("full").and_then(Value::as_bool) == Some(true);
        match last {
            Some((e, before)) if e == epoch && !full => agent_base::scene_diff(&before, &now),
            _ => now,
        }
    }

    /// A note for the person's next message to the Assistant about the scene the model last
    /// saw (see [`agent_base::scene_note`]).
    pub(super) fn agent_scene_note(&mut self, ctx: &egui::Context) -> Option<String> {
        let id = egui::Id::new("agent.last_scene_summary");
        let epoch = fashioncraft::assistant::conversation_epoch();
        let last: (u64, Value) = ctx.data(|d| d.get_temp(id))?;
        let now = self.scene_summary();
        let (note, known) = agent_base::scene_note(&last, epoch, &now)?;
        if known {
            ctx.data_mut(|d| d.insert_temp(id, (epoch, now)));
        }
        Some(note)
    }

    /// Pieces lying on top of each other on the board move apart (a drafted garment's front and
    /// back are drawn in the same place): one undo step, board only.
    pub(super) fn agent_spread_board(&mut self) {
        let mut spread = self.project.template.clone();
        let ids: Vec<String> = spread.panels.iter().map(|p| p.id.clone()).collect();
        agent_build::spread_on_board(&mut spread, &ids);
        let commands: Vec<Command> = spread
            .panels
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                p.layout_2d != self.project.template.panels[*i].layout_2d
                    && p.layout_2d
                        != Some(fashioncraft::authoring::layout(&self.project.template, *i))
            })
            .map(|(_, p)| Command::BoardTransform {
                panel: p.id.clone(),
                origin: p.layout_2d.unwrap_or_default(),
                rotation_degrees: p.layout_rotation_degrees,
            })
            .collect();
        if !commands.is_empty() {
            self.edit_sequence(commands, &[], "Spread on board");
        }
    }

    /// Edits that lay new cloth on the drape need the simulation between steps.
    fn ready(&self) -> Result<(), String> {
        if self.pending {
            Err("Wait for the current simulation step to finish, then try again".into())
        } else {
            Ok(())
        }
    }

    fn agent_generic_edit(&mut self, args: &Value) -> Result<ToolResult, String> {
        let op = args
            .get("op")
            .and_then(Value::as_str)
            .ok_or("edit needs op (edit_ops lists them)")?;
        let fields = args.get("fields").cloned().unwrap_or(Value::Null);
        let command = agent_edit::parse(op, &fields)?;
        let clear_before = self.blocker().is_none();
        let before_garment = std::sync::Arc::clone(&self.scene.garment);
        let before_state = self.scene.state.clone();
        let sigs_before = self.snapshot_panel_signatures();
        let mut edited_panels = command_target_panels(&command);
        if !self.edit(command) {
            return Err(format!("{op} was refused: {}", self.status));
        }
        for id in self.changed_panels_since(&sigs_before) {
            if !edited_panels.contains(&id) {
                edited_panels.push(id);
            }
        }
        if let Err(err) = self.guard_change_for(clear_before, true, &edited_panels) {
            self.restore_scene_snapshot(before_garment, before_state);
            return Err(err);
        }
        Ok(ToolResult::text(format!(
            "{op} applied (undoable). {}",
            self.status
        )))
    }

    /// An attached file by the name the model was given.
    fn sent_file(&self, name: &str) -> Result<&fashioncraft::attachments::Attachment, String> {
        self.assistant
            .sent
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| {
                let names: Vec<&str> = self
                    .assistant
                    .sent
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect();
                format!(
                    "No attached file '{name}'. Attached: {}",
                    if names.is_empty() {
                        "nothing".into()
                    } else {
                        names.join(", ")
                    }
                )
            })
    }

    /// `place_graphic`: the picture is an attached image (from its file, or the copy
    /// FashionCraft kept when it was pasted), a `.png` or `.jpg` in Documents/FashionCraft, or a
    /// flat colour made for the job; files made here are kept in Documents/FashionCraft so the
    /// saved project can find them again.
    fn agent_place_graphic(&mut self, args: &Value) -> Result<ToolResult, String> {
        use agent_build::ImageSource;
        use fashioncraft::attachments::Payload;
        /// A picture on disk, or one to write there first.
        enum Picture {
            File(std::path::PathBuf),
            Staged(String, Vec<u8>),
        }
        let dir = fashioncraft::agent::documents_dir();
        let read_size = |path: &std::path::Path| {
            image::image_dimensions(path)
                .map_err(|e| format!("Cannot read the picture {}: {e}", path.display()))
        };
        let (picture, size) = match agent_build::image_source(args)? {
            ImageSource::File(name) => {
                let path = dir.join(&name);
                if !path.is_file() {
                    return Err(format!("No file '{name}' in {}", dir.display()));
                }
                let size = read_size(&path)?;
                (Picture::File(path), size)
            }
            ImageSource::Swatch { rgb, circle } => (
                Picture::Staged(
                    agent_build::swatch_name(rgb, circle),
                    agent_build::swatch_png(rgb, circle)?,
                ),
                (agent_build::SWATCH_PX, agent_build::SWATCH_PX),
            ),
            ImageSource::Attachment(name) => {
                let attachment = self.sent_file(&name)?;
                let on_disk = attachment.path.clone().filter(|p| {
                    p.is_file() && agent_build::has_extension(p, &agent_build::GRAPHIC_EXTENSIONS)
                });
                match (&attachment.payload, on_disk) {
                    (_, Some(path)) => {
                        let size = read_size(&path)?;
                        (Picture::File(path), size)
                    }
                    (
                        Payload::Image {
                            png_base64,
                            width,
                            height,
                        },
                        None,
                    ) => {
                        let png = fashioncraft::agent::unbase64(png_base64)
                            .ok_or("The attached picture could not be read")?;
                        (
                            Picture::Staged(agent_build::staged_png_name(&name, &png), png),
                            (*width, *height),
                        )
                    }
                    _ => return Err(format!("'{name}' is not a picture")),
                }
            }
        };
        // Everything is checked before a file is written or an image registered.
        agent_build::place_graphic(&self.project.template, args, "image_0", size)?;
        let path = match picture {
            Picture::File(path) => path,
            Picture::Staged(name, bytes) => {
                std::fs::create_dir_all(&dir)
                    .map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
                let path = dir.join(name);
                if !path.is_file() {
                    std::fs::write(&path, &bytes)
                        .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
                }
                path
            }
        };
        let known = self.project.image_assets.iter().any(|a| a.path == path);
        let asset = self.asset_for(path);
        let result = agent_build::place_graphic(&self.project.template, args, &asset, size)
            .and_then(|b| self.apply_build(b));
        if result.is_err() && !known {
            self.project.image_assets.retain(|a| a.id != asset);
        }
        result
    }

    /// `attach_prop_3d`: a built-in shape, or a 3D file attached or in Documents/FashionCraft.
    fn agent_attach_prop(&mut self, args: &Value) -> Result<ToolResult, String> {
        use agent_build::PropSource;
        let dir = fashioncraft::agent::documents_dir();
        let file = match agent_build::prop_source(args)? {
            PropSource::Primitive => None,
            PropSource::File(name) => {
                let path = dir.join(&name);
                if !path.is_file() {
                    return Err(format!("No file '{name}' in {}", dir.display()));
                }
                Some(path)
            }
            PropSource::Attachment(name) => {
                let path = self.sent_file(&name)?.path.clone().ok_or(
                    "This file was pasted, not opened from disk: ask the person to attach the \
                     file itself",
                )?;
                if !path.is_file()
                    || !agent_build::has_extension(&path, &agent_build::PROP_EXTENSIONS)
                {
                    return Err(format!(
                        "'{name}' is not a 3D file ({}) on disk",
                        agent_build::PROP_EXTENSIONS.join(", ")
                    ));
                }
                Some(path)
            }
        };
        let build = match file {
            None => agent_build::attach_prop(&self.project.template, args, None)?,
            Some(path) => {
                let label = path
                    .file_stem()
                    .map_or_else(|| "Prop".into(), |s| s.to_string_lossy().into_owned());
                let mesh = fashioncraft::mesh_import::load(&path)?;
                agent_build::attach_prop(&self.project.template, args, Some((&label, &mesh)))?
            }
        };
        self.apply_build(build)
    }

    /// Applies a built change through the history, then lays a new piece on the drape.
    fn apply_build(&mut self, build: Build) -> Result<ToolResult, String> {
        // The drape before the change: used both to lay a new piece on it and to restore the
        // exact 3D state if the change is later rolled back.
        let before_garment = std::sync::Arc::clone(&self.scene.garment);
        let before_state = self.scene.state.clone();
        let before = build.lay.as_ref().map(|_| {
            (
                self.project.template.clone(),
                std::sync::Arc::clone(&before_garment),
                before_state.clone(),
                build.commands.clone(),
            )
        });
        let clear_before = self.blocker().is_none();
        let sigs_before = self.snapshot_panel_signatures();
        if !self.edit_sequence(build.commands, &build.names, build.history_name) {
            return Err(self.status.clone());
        }
        if let (Some(lay), Some(before)) = (&build.lay, before)
            && let Err(e) = self.lay_new_piece(lay, before)
        {
            // Left where new pieces are laid out, it would be dragged through the garment when
            // simulated: take the change back instead.
            self.rollback_last_edit();
            self.restore_scene_snapshot(before_garment, before_state);
            return Err(format!(
                "The new piece could not start on the garment ({e}), so nothing was changed. \
                 Add details before simulating (right after draft_garment), or reset the drape \
                 with command_run simulation.reset, add it, then simulate"
            ));
        }
        let mut touched = self.changed_panels_since(&sigs_before);
        if let Some(lay) = &build.lay {
            let lay_piece = match lay {
                Lay::Up { piece, .. } | Lay::Down { piece, .. } | Lay::Over { piece, .. } => piece,
            };
            if !touched.contains(lay_piece) {
                touched.push(lay_piece.clone());
            }
        }
        // Ruffles follow the garment they hang from (see guard_change_for).
        if clear_before && self.start_problem().is_some() {
            self.relay_hanging_details();
        }
        if clear_before && self.start_problem().is_some() {
            self.separate_ogc_for_panels(&touched);
        }
        // A change must not leave cloth starting inside other cloth or the body: the simulation
        // would refuse to run.
        if clear_before && let Some(problem) = self.start_problem() {
            self.rollback_last_edit();
            self.restore_scene_snapshot(before_garment, before_state);
            return Err(format!(
                "That change would make cloth start inside other cloth or the body ({problem}), \
                 so it was undone. Place the piece clear instead (place_piece on an arrangement \
                 point; a sleeve with set_sleeve), or move it less"
            ));
        }
        let done = build.done;
        Ok(ToolResult::text(done))
    }

    /// A point on the body's vertical axis (or the garment's middle without a body).
    fn body_axis(&self) -> DVec3 {
        let surface = &self.scene.collider.surface;
        if surface.vertices.is_empty() || self.project.avatar_removed {
            self.scene.state.x.iter().sum::<DVec3>() / self.scene.state.x.len().max(1) as f64
        } else {
            surface.vertices.iter().sum::<DVec3>() / surface.vertices.len() as f64
        }
    }

    fn lay_new_piece(
        &mut self,
        lay: &Lay,
        (template, garment, state, commands): (
            fashioncraft::garment::GarmentTemplate,
            std::sync::Arc<fashioncraft::garment::CompiledGarment>,
            fashioncraft::model::State,
            Vec<Command>,
        ),
    ) -> Result<(), String> {
        use fashioncraft::garment::sdf_arrange::{self, ArrangeOptions};
        let body = self.scene.collider.surface.clone();
        let active_collider = (!self.project.avatar_removed && !body.vertices.is_empty())
            .then_some(&*self.scene.collider);
        let (piece_id, host_id) = match lay {
            Lay::Over { piece, host, .. } => (piece.clone(), Some(host.clone())),
            Lay::Up { piece, .. } | Lay::Down { piece, .. } => (piece.clone(), None),
        };
        // Every other piece where it was draped (as far as the change allows).
        let mut start = agent_build::compose(&template, &commands)
            .map(|edit| edit.state_keeping_drape(&garment, &state))
            .ok()
            .filter(|s| s.x.len() == self.scene.state.x.len())
            .unwrap_or_else(|| self.scene.state.clone());
        // Adding a stitching line remeshes `host`; lift any sub-millimetre chordal dip of the
        // retriangulated host out of the avatar before projecting the overlay onto it.
        if let (Some(host), Some(collider)) = (&host_id, active_collider) {
            let trigger = (self.settings.contact.radius * 0.7).max(0.002);
            let target = self.settings.contact.radius + 0.001;
            sdf_arrange::lift_remeshed_panel_clear(
                &self.scene.garment,
                &mut start.x,
                host,
                collider,
                trigger,
                target,
            );
        }
        let mut sep_panels = vec![piece_id];
        if let Some(host) = host_id {
            sep_panels.push(host);
        }
        let base = self.settings.contact.radius * 2. + 0.002;
        let mut last = String::new();
        // Off the cloth by the contact distance, or further where the drape curves or folds.
        for clearance in [base, 2. * base, 4. * base] {
            let placed = agent_build::lay_with_collider(
                &self.scene.garment,
                &start.x,
                lay,
                clearance,
                self.body_axis(),
                active_collider,
            );
            if placed.is_empty() {
                return Err("nothing to lay".into());
            }
            let mut candidate = start.clone();
            for (v, p) in placed {
                if v < candidate.x.len() {
                    candidate.x[v] = p;
                    candidate.v[v] = DVec3::ZERO;
                }
            }
            let valid = fashioncraft::vbd::VbdSolver::new(
                self.scene.garment.clone(),
                Some(&body),
                &candidate,
            )
            .map(|_| ())
            .or_else(|_| {
                let mut opts = ArrangeOptions::from_contact_radius(self.settings.contact.radius);
                opts.cloth_clearance_m = opts.cloth_clearance_m.max(clearance);
                opts.max_wall_time = Some(Duration::from_millis(800));
                sdf_arrange::separate_for_ogc(
                    &self.project.template,
                    &self.scene.garment,
                    &mut candidate,
                    active_collider,
                    &sep_panels,
                    opts,
                )
                .map(|_| ())
            });
            match valid {
                Ok(()) => {
                    self.playing = false;
                    self.scene.state = candidate;
                    self.issue.invalidate();
                    self.generation += 1;
                    self.metrics = None;
                    self.grab = None;
                    self.agent.blocker = None;
                    return Ok(());
                }
                Err(e) => last = e,
            }
        }
        Err(self.name_faces(&last))
    }

    /// Capture per-panel serialized signatures (`panel` + `panel_wraps` + `panel_layers`) so
    /// tools that build or undo multiple panels can pass exact changed IDs to OGC separation.
    pub(super) fn snapshot_panel_signatures(&self) -> std::collections::BTreeMap<String, Vec<u8>> {
        self.project
            .template
            .panels
            .iter()
            .filter_map(|p| {
                let sig = serde_json::to_vec(&(
                    p,
                    self.project.template.panel_wraps.get(&p.id),
                    self.project.template.panel_layers.get(&p.id),
                ))
                .ok()?;
                Some((p.id.clone(), sig))
            })
            .collect()
    }

    /// Panel IDs added or modified relative to a prior [`Self::snapshot_panel_signatures`].
    pub(super) fn changed_panels_since(
        &self,
        before: &std::collections::BTreeMap<String, Vec<u8>>,
    ) -> Vec<String> {
        let now = self.snapshot_panel_signatures();
        self.project
            .template
            .panels
            .iter()
            .filter_map(|p| {
                let changed = match (before.get(&p.id), now.get(&p.id)) {
                    (Some(a), Some(b)) => a != b,
                    (None, Some(_)) => true,
                    _ => false,
                };
                changed.then(|| p.id.clone())
            })
            .collect()
    }

    /// Separate `edited_panels` and their directly sewn child bands/cuffs in 3D initial
    /// coordinates only (never altering 2D rest coordinates) so `VbdSolver::new` passes without
    /// OGC initial intersections. Returns whether separation succeeded.
    pub(super) fn separate_ogc_for_panels(&mut self, edited_panels: &[String]) -> bool {
        use fashioncraft::garment::sdf_arrange::{self, ArrangeOptions};
        let active_collider = (!self.project.avatar_removed
            && !self.scene.collider.surface.vertices.is_empty())
        .then_some(&*self.scene.collider);
        let mut candidate = self.scene.state.clone();
        let draped_edit = !edited_panels.is_empty()
            && edited_panels.iter().any(|id| {
                self.scene
                    .garment
                    .panels
                    .iter()
                    .find(|p| &p.id == id)
                    .is_some_and(|p| {
                        p.vertices.clone().any(|v| {
                            candidate.x[v].distance(self.scene.garment.arrangement_positions[v])
                                > 1e-6
                        })
                    })
            });
        let mut opts = if draped_edit {
            ArrangeOptions::for_draped_edit(self.settings.contact.radius)
        } else {
            ArrangeOptions::from_contact_radius(self.settings.contact.radius)
        };
        opts.max_wall_time = Some(Duration::from_millis(1500));
        match sdf_arrange::separate_for_ogc(
            &self.project.template,
            &self.scene.garment,
            &mut candidate,
            active_collider,
            edited_panels,
            opts,
        ) {
            Ok(report) if report.cleared => {
                self.scene.state = candidate;
                self.issue.invalidate();
                self.generation += 1;
                self.metrics = None;
                self.grab = None;
                self.agent.blocker = None;
                true
            }
            _ => false,
        }
    }

    /// Lays the ruffles again, hanging from what they are sewn to as it is now: after a reset
    /// (they have no place of their own on the body) or after the garment they hang from
    /// changed shape. All of them together, checked to start clear, off the cloth by the
    /// contact distance or further; if none works they stay as they were. Whether they moved.
    pub(super) fn relay_hanging_details(&mut self) -> bool {
        let mut candidate = self.scene.state.clone();
        if !relay_hanging_on_state(
            &self.project.template,
            &self.scene.garment,
            &mut candidate,
            &self.scene.collider,
            self.project.avatar_removed,
            self.settings.contact.radius,
            self.body_axis(),
        ) {
            return false;
        }
        self.scene.state = candidate;
        self.issue.invalidate();
        self.generation += 1;
        self.metrics = None;
        self.agent.blocker = None;
        true
    }

    /// [`Self::start_problem`], kept for as long as nothing has changed (the check builds a
    /// solver).
    pub(super) fn blocker(&mut self) -> Option<String> {
        let key = (
            self.generation,
            self.authoring.history.done().count(),
            self.scene.state.x.len(),
        );
        if let Some((k, known)) = &self.agent.blocker
            && *k == key
        {
            return known.clone();
        }
        let found = self.start_problem();
        self.agent.blocker = Some((key, found.clone()));
        found
    }

    /// After a change: if it left cloth starting inside other cloth or the body where it did
    /// not before, try OGC separation on `edited_panels` and their directly sewn child bands/cuffs
    /// first; if a conflict still stands, take the change back (when undoable) and refuse.
    pub(super) fn guard_change_for(
        &mut self,
        clear_before: bool,
        undoable: bool,
        edited_panels: &[String],
    ) -> Result<(), String> {
        if !clear_before {
            return Ok(());
        }
        // Ruffles follow the garment they hang from: laid again from it as it is now, the
        // change may start clear after all.
        if self.blocker().is_some() {
            self.relay_hanging_details();
        }
        // Coupled OGC separator on the edited panel(s) and their directly sewn child bands/cuffs
        // (3D initial positions only; never touches 2D rest geometry).
        if self.blocker().is_some() {
            self.separate_ogc_for_panels(edited_panels);
        }
        let Some(problem) = self.blocker() else {
            return Ok(());
        };
        if undoable {
            self.rollback_last_edit();
            return Err(format!(
                "That change would make cloth start inside other cloth or the body ({problem}), \
                 so it was undone. Place the piece clear instead (place_piece on an arrangement \
                 point; a sleeve with set_sleeve), or change less"
            ));
        }
        Err(format!(
            "That change left cloth starting inside other cloth or the body ({problem}). Clear \
             it before anything else: move that piece clear (place_piece, transform_piece) or \
             lay everything out again (command_run simulation.reset)"
        ))
    }

    /// Tools that build on the garment wait while cloth starts inside cloth: clearing that comes
    /// first. Looking, undoing, moving pieces and resetting stay open.
    pub(super) fn refuse_while_blocked(&mut self, name: &str) -> Option<String> {
        const BUILD: &[&str] = &[
            "create_piece",
            "move_points",
            "set_segment_length",
            "add_point",
            "add_dart",
            "add_pleats",
            "sew",
            "add_detail",
            "add_buttons",
            "add_trim",
            "place_graphic",
            "attach_prop_3d",
            "add_internal_line",
            "bend_segment",
            "style_line",
            "pin",
            "grab",
            "trace_on_body",
            "set_fabric",
            "set_fabric_parameters",
            "set_color",
            "measure_fabric",
            "grading",
            "points_of_measure",
            "render",
            "export_garment",
        ];
        if !BUILD.contains(&name) {
            return None;
        }
        let problem = self.blocker()?;
        Some(format!(
            "Not now: cloth starts inside other cloth or the body ({problem}), so the simulation \
             cannot run. Clear that first: command_run edit.undo, move that piece clear \
             (place_piece, transform_piece, set_sleeve) or command_run simulation.reset; then \
             go on."
        ))
    }

    /// A new pose, as an agent asks: with the cloth draped, the avatar moves into it gradually
    /// while the cloth simulates along (Pending); otherwise at once, taken back if the cloth
    /// would start inside the body.
    pub(super) fn agent_apply_pose(
        &mut self,
        pose: fashioncraft::fitting::AvatarPose,
    ) -> Result<Option<Pending>, String> {
        self.ready()?;
        if self.live().simulated {
            if !self.begin_pose_transition(pose) {
                return Err(self.status.clone());
            }
            return Ok(Some(Pending::Base(BasePending::Pose {
                started: Instant::now(),
            })));
        }
        let before = self.current_pose()?;
        let clear_before = self.blocker().is_none();
        if !self.apply_pose(pose) {
            return Err(self.status.clone());
        }
        if clear_before && let Some(problem) = self.blocker() {
            self.apply_pose(before);
            return Err(format!(
                "That pose would make cloth start inside the body ({problem}), so the avatar \
                 was put back. Simulate the garment first: then the avatar moves into a new pose \
                 gradually and the cloth follows."
            ));
        }
        Ok(None)
    }

    /// Whether the cloth can start simulating from where it is now: None, or why not (with
    /// the pieces named).
    pub(super) fn start_problem(&self) -> Option<String> {
        fashioncraft::vbd::VbdSolver::new(
            self.scene.garment.clone(),
            Some(&self.scene.collider.surface),
            &self.scene.state,
        )
        .err()
        .map(|e| self.name_faces(&e))
    }

    /// When the simulation stopped on an error (cloth starting inside other cloth or the body,
    /// or OGC failing mid-drape): the error with the pieces named, and what to do.
    pub(super) fn simulation_problem(&self) -> Option<Value> {
        let error = self.simulation_error.as_ref()?;
        Some(classify_simulation_problem(
            error,
            self.start_problem().is_some(),
            self.name_faces(error),
        ))
    }
}

fn classify_simulation_problem(error: &str, has_start_problem: bool, named_error: String) -> Value {
    let starts_inside = error.contains("initial intersection")
        || (!error.contains("numerically unresolved") && error.contains("intersection"))
        || has_start_problem;
    let unresolved = !starts_inside && error.contains("numerically unresolved");
    json!({
        "simulation_paused": true,
        "error": named_error,
        "what_to_do": if starts_inside {
            "Cloth starts inside other cloth or the body, so the simulation cannot run. Undo \
             the change that caused it (command_run edit.undo), or move that piece clear \
             (place_piece on an arrangement point; a sleeve with set_sleeve), or lay \
             everything out again (command_run simulation.reset). Then simulate."
        } else if unresolved {
            "The draped cloth hit a tight pinch during simulation (its current state was kept \
             unchanged and still starts clear). Widen, ease, or loosen the pinched area or \
             seams before simulating again — you do not need simulation.reset unless you want \
             to re-arrange every layer."
        } else {
            "Read the error, change what caused it, then simulate again."
        },
    })
}

impl Atelier {
    /// The solver's "faces A and B" with the piece (or the avatar) each belongs to.
    fn name_faces(&self, message: &str) -> String {
        name_faces_in(&self.scene.garment, &self.scene.state.x, message)
    }

    fn agent_transform(&mut self, args: &Value) -> Result<ToolResult, String> {
        let template = &self.project.template;
        let build = match args.get("space").and_then(Value::as_str) {
            Some("board") => agent_build::move_on_board(template, args)?,
            Some("3d") => {
                let mut ids: Vec<String> = Vec::new();
                if let Some(p) = args.get("piece").and_then(Value::as_str) {
                    ids.push(agent_ops::find_piece(template, p)?.id.clone());
                }
                for p in args
                    .get("pieces")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    ids.push(
                        agent_ops::find_piece(template, p.as_str().unwrap_or(""))?
                            .id
                            .clone(),
                    );
                }
                let x = &self.scene.state.x;
                let vertices: Vec<usize> = self
                    .scene
                    .garment
                    .panels
                    .iter()
                    .filter(|p| ids.contains(&p.id))
                    .flat_map(|p| p.vertices.clone())
                    .filter(|v| *v < x.len())
                    .collect();
                let pivot =
                    vertices.iter().map(|v| x[*v]).sum::<DVec3>() / vertices.len().max(1) as f64;
                agent_build::move_in_3d(template, args, pivot)?
            }
            _ => return Err("space: board or 3d".into()),
        };
        self.apply_build(build)
    }

    fn agent_style_line(&mut self, args: &Value) -> Result<ToolResult, String> {
        use super::style_lines::{StyleMode, edge_pick_at, seam_partners, style_command};
        let template = &self.project.template;
        let panel = agent_ops::find_piece(
            template,
            args.get("piece").and_then(Value::as_str).unwrap_or(""),
        )?
        .id
        .clone();
        let segment = args
            .get("segment")
            .and_then(Value::as_str)
            .ok_or("'segment' is missing")?;
        let mode = match args.get("mode").and_then(Value::as_str) {
            Some("edit") => StyleMode::Edit,
            Some("move") => StyleMode::Move,
            Some("scale") => StyleMode::Scale,
            _ => return Err("mode: edit, move or scale".into()),
        };
        let w = triple(args.get("move_cm")).ok_or("move_cm: [x, y, z] in world cm")?;
        let at = number(args, "at").unwrap_or(0.5).clamp(0.01, 0.99);
        let pick = edge_pick_at(
            &self.scene.garment,
            &self.scene.state.x,
            &panel,
            segment,
            at,
        )
        .ok_or_else(|| format!("{panel}.{segment} is not an outline segment on the cloth"))?;
        let mut picks = vec![pick.clone()];
        if args.get("across_seams").and_then(Value::as_bool) != Some(false) {
            picks.extend(seam_partners(
                template,
                &self.scene.garment,
                &self.scene.state.x,
                &pick,
            ));
        }
        let command =
            style_command(template, mode, &picks, w).ok_or("That move changes nothing")?;
        let partners = picks.len() - 1;
        if !self.edit(command) {
            return Err(self.status.clone());
        }
        Ok(ToolResult::text(format!(
            "Style line {panel}.{segment} changed{}; seams along it take up the length \
             difference. The drape is kept: simulate to settle",
            if partners > 0 {
                format!(" with {partners} segment(s) across its seams")
            } else {
                String::new()
            }
        )))
    }

    /// The cloth points of a piece within `radius` of its material point `at`.
    fn points_near(&self, panel: &str, at: DVec2, radius: f64) -> Vec<usize> {
        let garment = &self.scene.garment;
        garment
            .panels
            .iter()
            .find(|p| p.id == panel)
            .map(|p| {
                p.vertices
                    .clone()
                    .filter(|v| garment.mesh.uv[*v].distance(at) <= radius)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn agent_pin(&mut self, args: &Value) -> Result<ToolResult, String> {
        self.ready()?;
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let before = self.authoring.history.done().count();
        if action == "remove_all" {
            self.delete_all_pins();
        } else {
            let panel = agent_ops::find_piece(
                &self.project.template,
                args.get("piece").and_then(Value::as_str).unwrap_or(""),
            )?
            .id
            .clone();
            let at = pair(args.get("at_cm")).ok_or("at_cm: [x, y] on the piece, cm")?;
            let radius = number(args, "radius_cm").unwrap_or(2.) / 100.;
            let mut vertices = self.points_near(&panel, at, radius);
            if vertices.is_empty() {
                return Err(format!(
                    "No cloth of {panel} within {:.1} cm of ({:.1}, {:.1}) cm: see piece_detail",
                    radius * 100.,
                    at.x * 100.,
                    at.y * 100.
                ));
            }
            match action {
                "add" => self.apply_pins(&vertices, true),
                "remove" => self.apply_pins(&vertices, false),
                "move" => {
                    let by = triple(args.get("move_cm")).ok_or("move_cm: [x, y, z] world cm")?;
                    vertices.retain(|v| self.scene.garment.authored_holds[*v]);
                    if vertices.is_empty() {
                        return Err("No pins there to move".into());
                    }
                    self.apply_pin_move(&vertices, by);
                }
                _ => return Err("action: add, remove, remove_all or move".into()),
            }
        }
        if self.authoring.history.done().count() == before {
            return Err(self.status.clone());
        }
        Ok(ToolResult::text(format!("{} (undoable)", self.status)))
    }

    fn agent_grab(&mut self, args: &Value) -> Result<Pending, String> {
        self.ready()?;
        let panel = agent_ops::find_piece(
            &self.project.template,
            args.get("piece").and_then(Value::as_str).unwrap_or(""),
        )?
        .id
        .clone();
        let at = pair(args.get("at_cm")).ok_or("at_cm: [x, y] on the piece, cm")?;
        let pull = triple(args.get("pull_cm")).ok_or("pull_cm: [x, y, z] world cm")?;
        if pull.length() > 1. {
            return Err("A pull of more than 1 m is surely a mistake".into());
        }
        let seconds = number(args, "seconds").unwrap_or(3.).clamp(0.5, 20.);
        let garment = &self.scene.garment;
        let weights = garment
            .material_point(&panel, at)
            .filter(|w| !w.is_empty())
            .ok_or("No cloth there: see piece_detail")?;
        let mut vertices = [weights[0].0; 3];
        let mut w = [0.; 3];
        for (k, (v, weight)) in weights.iter().take(3).enumerate() {
            vertices[k] = *v;
            w[k] = *weight;
        }
        let x = &self.scene.state.x;
        let point: DVec3 = vertices.iter().zip(w).map(|(v, w)| x[*v] * w).sum();
        let range = garment
            .panels
            .iter()
            .find(|p| p.id == panel)
            .ok_or("No such piece on the cloth")?;
        let patch = fashioncraft::vbd::grab::surface_patch(
            &garment.mesh,
            x,
            range.triangles.clone(),
            vertices,
            point,
            0.03,
        );
        self.grab = Some(Grab {
            patch,
            vertices,
            weights: w,
            target: point + pull,
            stiffness: 150. * self.grab_strength,
        });
        self.playing = true;
        Ok(Pending::Base(BasePending::Grab {
            until: Instant::now() + Duration::from_secs_f64(seconds),
            seconds,
        }))
    }

    fn agent_trace(&mut self, args: &Value) -> Result<ToolResult, String> {
        self.ready()?;
        if !self.avatar_shown() || self.scene.collider.surface.vertices.is_empty() {
            return Err("Show the avatar to trace on it".into());
        }
        let surface = self.scene.collider.surface.clone();
        let mut vertices: Vec<usize> = Vec::new();
        for p in args
            .get("points_cm")
            .and_then(Value::as_array)
            .ok_or("points_cm: [[x, y, z], …] world cm")?
        {
            let p = triple(Some(p)).ok_or("Each point is [x, y, z] in cm")?;
            let (on, triangle, _) = self.scene.collider.nearest_point(p);
            let corner = surface.triangles[triangle]
                .into_iter()
                .min_by(|a, b| {
                    surface.vertices[*a]
                        .distance(on)
                        .total_cmp(&surface.vertices[*b].distance(on))
                })
                .unwrap_or(0);
            if vertices.last() != Some(&corner) {
                vertices.push(corner);
            }
        }
        if vertices.len() < 3 {
            return Err("Give at least three distinct points on the body".into());
        }
        let before = self.project.template.panels.len();
        self.trace_through(vertices);
        if self.project.template.panels.len() == before {
            return Err(self.status.clone());
        }
        let id = self
            .project
            .template
            .panels
            .last()
            .map(|p| p.id.clone())
            .unwrap_or_default();
        Ok(ToolResult::text(format!(
            "Traced piece {id}. {} (undoable)",
            self.status
        )))
    }

    fn simulation_json(&self) -> Value {
        let s = &self.settings;
        let quality = super::environment_ui::PRESETS
            .iter()
            .find(|(_, dt, it, _)| (dt - s.dt).abs() < 1e-9 && *it == s.iterations)
            .map(|(n, ..)| n.to_lowercase());
        json!({
            "quality": quality,
            "time_step_s": s.dt,
            "iterations": s.iterations,
            "gpu": self.gpu,
            "damping": s.damping,
            "friction": s.friction,
            "collision_distance_mm": (s.contact.radius * 10000.).round() / 10.,
            "gravity_m_s2": -s.gravity.y,
            "wind_m_s": s.wind.as_ref().map(|w| (w.velocity.length() * 10.).round() / 10.),
            "floor_height_cm": s.floor.map(cm),
            "particle_distance_mm": self.mesh_mm,
            "full_speed_falls": s.max_substeps > 4,
        })
    }

    fn agent_simulation_settings(&mut self, args: &Value) -> Result<ToolResult, String> {
        let presets: Vec<(&str, f64, usize)> = super::environment_ui::PRESETS
            .iter()
            .map(|(n, dt, it, _)| (*n, *dt, *it))
            .collect();
        let body_floor = self
            .scene
            .collider
            .surface
            .vertices
            .iter()
            .map(|v| v.y)
            .fold(f64::INFINITY, f64::min);
        let mut changed =
            agent_base::change_simulation(&mut self.settings, args, &presets, body_floor)?;
        if let Some(b) = args.get("gpu").and_then(Value::as_bool) {
            self.gpu = b;
            changed.push("gpu");
        }
        let mut note = String::new();
        if let Some(mm) = number(args, "particle_distance_mm") {
            self.mesh_mm = mm.clamp(8., 60.);
            self.remesh();
            changed.push("particle distance");
            note = " The cloth was remeshed and the drape restarted: simulate.".into();
        }
        Ok(ToolResult::json(&json!({
            "changed": changed,
            "settings": self.simulation_json(),
            "note": format!("Settings apply from the next simulation step.{note}"),
        })))
    }

    fn camera_json(&self) -> Value {
        let c = &self.camera;
        json!({
            "yaw_degrees": (c.yaw.to_degrees() * 10.).round() / 10.,
            "pitch_degrees": (c.pitch.to_degrees() * 10.).round() / 10.,
            "distance_cm": cm(f64::from(c.distance)),
            "target_cm": [cm(f64::from(c.target.x)), cm(f64::from(c.target.y)), cm(f64::from(c.target.z))],
            "fov_degrees": c.fov_degrees,
            "orthographic": c.orthographic,
        })
    }

    /// Turns the 3D view to a named view, as the View menu does.
    fn turn_to(&mut self, ctx: &egui::Context, view: &str) -> Result<(), String> {
        use commands::CommandId as Id;
        let id = match view {
            "front" => Id::ViewFront,
            "back" => Id::ViewBack,
            "left" => Id::ViewAvatarLeft,
            "right" => Id::ViewAvatarRight,
            "three_quarter_left" => Id::ViewThreeQuarterLeft,
            "three_quarter_right" => Id::ViewThreeQuarterRight,
            "top" => Id::ViewTop,
            "bottom" => Id::ViewBottom,
            "isometric" => {
                self.camera
                    .apply_preset(crate::render::PresetView::Isometric);
                return Ok(());
            }
            other => return Err(format!("No view '{other}'")),
        };
        self.invoke_command(id, ctx);
        Ok(())
    }

    fn agent_camera(
        &mut self,
        ctx: &egui::Context,
        args: &Value,
    ) -> Result<Option<Pending>, String> {
        if let Some(view) = args.get("view").and_then(Value::as_str) {
            self.turn_to(ctx, view)?;
        }
        let bounds = self.view_bounds();
        let scene_bounds = bounds.garment.or(bounds.all);
        let frame_points = self.framing_points(false);
        let default_rect = || egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 960.));
        let viewport_rect = self
            .authoring
            .selection
            .garment_rect
            .map(|r| egui::Rect::from_min_size(egui::Pos2::ZERO, r.size() * ctx.pixels_per_point()))
            .filter(|r| r.width() >= 64. && r.height() >= 64.)
            .unwrap_or_else(default_rect);
        if let Some(fov) = apply_camera_overrides(
            &mut self.camera,
            args,
            &frame_points,
            scene_bounds,
            viewport_rect,
        ) {
            self.prefs.camera_fov_degrees = fov;
        }
        ctx.request_repaint();
        if args.get("screenshot").and_then(Value::as_bool) == Some(true) {
            return Ok(Some(Pending::Base(BasePending::Shot {
                frames: 0,
                text: serde_json::to_string(&self.camera_json()).unwrap_or_default(),
            })));
        }
        Ok(None)
    }

    fn agent_render_settings(&mut self, args: &Value) -> Result<ToolResult, String> {
        use super::garment_display::GarmentStyle;
        let display = &mut self.prefs.garment_display;
        if let Some(style) = args.get("style").and_then(Value::as_str) {
            display.style = match style {
                "textured_thick" => GarmentStyle::TexturedThick,
                "textured" => GarmentStyle::Textured,
                "plain" => GarmentStyle::Plain,
                "translucent" => GarmentStyle::Translucent,
                other => return Err(format!("No style '{other}'")),
            };
        }
        if let Some(on) = args.get("high_quality").and_then(Value::as_bool) {
            display.high_quality = on;
        }
        let view = json!({
            "style": format!("{:?}", display.style).to_lowercase(),
            "high_quality": display.high_quality,
        });
        let render = self.authoring.render.agent_settings(args)?;
        Ok(ToolResult::json(&json!({"render": render, "view": view})))
    }

    fn agent_avatar_maker(&mut self, args: &Value) -> Result<ToolResult, String> {
        use fashioncraft::avatar_look::{self, LookChoice};
        use fashioncraft::avatar_maker::MEASURES;
        let (current, current_look) = self.authoring.avatar_maker.current();
        let mut body = agent_base::macro_body(args, current)?;
        let targets = fashioncraft::avatar_maker::MacroTargets::bundled()?;
        // A height in cm: the setting that reaches it with the others as given.
        if let Some(cm) = args.get("height_cm").and_then(Value::as_f64) {
            body.height = targets.height_for(&body, cm)?;
        }
        let height_cm = (targets.height_cm(&body)? * 10.).round() / 10.;
        let mut look: LookChoice = current_look;
        let explicit_skin = args
            .get("look")
            .and_then(Value::as_object)
            .and_then(|l| l.get("skin"))
            .is_some();
        if !explicit_skin && (args.get("sex").is_some() || args.get("gender").is_some()) {
            look.skin = super::avatar_maker_ui::swap_skin_for_sex(look.skin, body.gender >= 0.5);
        }
        if let Some(l) = args.get("look").and_then(Value::as_object) {
            let choose = |key: &str,
                          options: &[&'static str]|
             -> Result<Option<Option<&'static str>>, String> {
                match l.get(key).and_then(Value::as_str) {
                    None => Ok(None),
                    Some("none") => Ok(Some(None)),
                    Some(name) => options
                        .iter()
                        .find(|o| o.eq_ignore_ascii_case(name))
                        .map(|o| Some(Some(*o)))
                        .ok_or_else(|| {
                            format!("No {key} '{name}'. They are: {}", options.join(", "))
                        }),
                }
            };
            let names = |list: &[(&'static str, &'static str)]| -> Vec<&'static str> {
                list.iter().map(|(n, _)| *n).collect()
            };
            if let Some(v) = choose("skin", &names(&avatar_look::SKINS))? {
                look.skin = v;
            }
            if let Some(v) = choose("eyes", &names(&avatar_look::EYE_COLOURS))? {
                look.eyes = v;
            }
            if let Some(v) = choose("eyebrows", &names(&avatar_look::EYEBROWS))? {
                look.eyebrows = v;
            }
            if let Some(v) = choose("eyelashes", &names(&avatar_look::EYELASHES))? {
                look.eyelashes = v;
            }
            if let Some(v) = choose("hair", &names(&avatar_look::HAIR))? {
                look.hair = v;
            }
            let colours: Vec<&'static str> =
                avatar_look::HAIR_COLOURS.iter().map(|(n, ..)| *n).collect();
            if let Some(v) = choose("hair_colour", &colours)? {
                look.hair_colour = v;
            }
        }
        let settings = json!({
            "height_cm": height_cm,
            "sex": if body.gender >= 0.5 { "male" } else { "female" },
            "gender": body.gender, "age_years": body.age_years, "muscle": body.muscle,
            "weight": body.weight, "height": body.height, "proportions": body.proportions,
            "cupsize": body.cupsize, "firmness": body.firmness, "bulge_cm": body.bulge_cm,
            "african": body.african, "asian": body.asian, "european": body.european,
            "measures": MEASURES.iter().zip(body.measures).map(|((n, _), v)| ((*n).to_owned(), json!(v))).collect::<serde_json::Map<_, _>>(),
            "look": {"skin": look.skin, "eyes": look.eyes, "eyebrows": look.eyebrows,
                     "eyelashes": look.eyelashes, "hair": look.hair, "hair_colour": look.hair_colour},
        });
        self.authoring.avatar_maker.set(body, look);
        if args.get("make").and_then(Value::as_bool) != Some(true) {
            return Ok(ToolResult::json(&json!({
                "settings": settings,
                "note": "Not made yet: call again with make true to build this body and use it",
                "skins": avatar_look::SKINS.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
                "hair": avatar_look::HAIR.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            })));
        }
        self.ready()?;
        let obj = super::avatar_library_ui::write_made_avatar(&self.output, &body, &look)?;
        self.install_avatar_file(&obj)?;
        Ok(ToolResult::json(&json!({
            "made": true,
            "settings": settings,
            "note": "The avatar is the new body. The drape was reset: simulate again (pieces \
                     drafted for the old body may need draft_garment again).",
        })))
    }

    fn agent_pose_joints(&mut self, args: &Value) -> Result<ToolResult, String> {
        if self.project.avatar_removed {
            return Err("There is no avatar to pose".into());
        }
        let mut pose = self.current_pose()?;
        let bones = fashioncraft::avatar_rig::built_in_bone_names(&pose.joints);
        let list = args.get("list").and_then(Value::as_bool) == Some(true);
        let joints = args.get("joints").and_then(Value::as_object);
        let reset = args.get("reset").and_then(Value::as_bool) == Some(true);
        if list || (joints.is_none() && !reset) {
            return Ok(ToolResult::json(&json!({
                "bones": bones,
                "turned": pose.pose.0,
                "units": "degrees about world x (the avatar's left), y (up), z (front), at rest",
            })));
        }
        self.ready()?;
        agent_base::change_pose(&mut pose.pose, joints, reset, &bones)?;
        let turned = pose.pose.0.clone();
        if self.agent_apply_pose(pose)?.is_some() {
            return Ok(ToolResult::json(&json!({
                "turned": turned,
                "note": "The avatar is moving into the pose gradually while the cloth follows; \
                         simulate to let it finish.",
            })));
        }
        Ok(ToolResult::json(&json!({
            "turned": turned,
            "note": "Posed. The drape restarts from the arrangement: simulate again.",
        })))
    }

    fn agent_measure_fabric(&mut self, args: &Value) -> Result<Pending, String> {
        use fashioncraft::fabric_kit;
        let m = agent_base::fabric_measurements(args)?;
        let pieces = match args.get("pieces").and_then(Value::as_array) {
            Some(list) => list
                .iter()
                .map(|p| {
                    agent_ops::find_piece(&self.project.template, p.as_str().unwrap_or(""))
                        .map(|p| p.id.clone())
                })
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
        };
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Measured fabric")
            .to_owned();
        let measurements = Box::new(m.clone());
        let thread = std::thread::spawn(move || {
            fabric_kit::fit(
                &m,
                fabric_kit::FitOptions::default(),
                &mut |_| {},
                &std::sync::atomic::AtomicBool::new(false),
            )
        });
        Ok(Pending::Base(BasePending::Fit {
            thread,
            name,
            pieces,
            measurements,
        }))
    }

    fn use_measured_fabric(
        &mut self,
        name: &str,
        pieces: &[String],
        measurements: &fashioncraft::fabric_kit::Measurements,
        report: fashioncraft::fabric_kit::FitReport,
    ) -> Result<ToolResult, String> {
        let provenance = fashioncraft::garment::template::FabricProvenance::measured(
            measurements,
            &report.properties,
        );
        let every = pieces.is_empty();
        let targets: Vec<String> = if every {
            self.project
                .template
                .panels
                .iter()
                .take(1)
                .map(|p| p.id.clone())
                .collect()
        } else {
            pieces.to_vec()
        };
        for panel in &targets {
            if !self.edit(Command::Fabric {
                panel: panel.clone(),
                name: name.to_owned(),
                properties: report.properties.clone(),
                all_panels: every,
                provenance: Some(provenance.clone()),
            }) {
                return Err(self.status.clone());
            }
        }
        // The friction is a simulation setting, as in the Measure fabric window: it is not on
        // the Undo history, so the reply says how to put it back.
        let friction_before = self.settings.friction;
        if let Some(mu) = report.friction {
            self.settings.friction = mu;
        }
        let shown = |v: f64| (v * 1000.).round() / 1000.;
        let undo = match report.friction {
            Some(mu) if mu != friction_before => format!(
                "Edit › Undo (command_run edit.undo) gives the pieces their earlier fabric. The \
                 simulation's friction changed from {} to {}: that is a simulation setting, not \
                 on the Undo history; simulation_settings with friction {} puts it back.",
                shown(friction_before),
                shown(mu),
                shown(friction_before)
            ),
            _ => "Edit › Undo (command_run edit.undo) gives the pieces their earlier fabric."
                .to_owned(),
        };
        let p = &report.properties;
        Ok(ToolResult::json(&json!({
            "fabric": name,
            "given_to": if every { json!("every piece") } else { json!(targets) },
            "weight_gsm": (p.density * 1000.).round(),
            "thickness_mm": (p.thickness * 10000.).round() / 10.,
            "warp_n_per_m": p.warp.round(), "weft_n_per_m": p.weft.round(),
            "shear_n_per_m": p.shear.round(),
            "bending_warp_n_m": p.bend_warp, "bending_weft_n_m": p.bend_weft,
            "friction": report.friction,
            "checks": report.checks.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>(),
            "notes": report.notes.iter().map(|n| n.english()).collect::<Vec<_>>(),
            "virtual_tests": report.solves,
            "undoable": report.friction.is_none_or(|mu| mu == friction_before),
            "undo": undo,
        })))
    }

    fn agent_points_of_measure(&mut self, args: &Value) -> Result<ToolResult, String> {
        use super::grading_ui::edit;
        use fashioncraft::garment::grading::pom;
        let list = |template: &fashioncraft::garment::GarmentTemplate| {
            pom::table(template)
                .into_iter()
                .map(|r| {
                    json!({
                        "id": r.id, "name": r.name, "tolerance_cm": cm(r.tolerance_m),
                        "base_cm": r.base.as_ref().ok().map(|v| cm(*v)),
                        "sizes_cm": r.values.iter().map(|(s, v)| json!({"size": s, "cm": v.as_ref().ok().map(|v| cm(*v))})).collect::<Vec<_>>(),
                    })
                })
                .collect::<Vec<_>>()
        };
        let action = args.get("action").and_then(Value::as_str).unwrap_or("list");
        if action == "list" {
            return Ok(ToolResult::json(
                &json!({"points_of_measure": list(&self.project.template)}),
            ));
        }
        let template = &self.project.template;
        if template.grading.is_none() {
            return Err("The garment has no sizes yet: grading create first".into());
        }
        let tolerance = number(args, "tolerance_cm").map(|t| t / 100.);
        let change = match action {
            "add" => {
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("'name' is missing")?
                    .to_owned();
                let kind = if let Some(segments) = args.get("segments").and_then(Value::as_array) {
                    let pairs: Vec<(String, String)> = segments
                        .iter()
                        .map(|s| {
                            let p = agent_ops::find_piece(
                                template,
                                s.get("piece").and_then(Value::as_str).unwrap_or(""),
                            )?;
                            Ok((
                                p.id.clone(),
                                s.get("segment")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned(),
                            ))
                        })
                        .collect::<Result<_, String>>()?;
                    let refs: Vec<(&str, &str)> = pairs
                        .iter()
                        .map(|(a, b)| (a.as_str(), b.as_str()))
                        .collect();
                    pom::length(&refs)
                } else {
                    let panel = agent_ops::find_piece(
                        template,
                        args.get("piece").and_then(Value::as_str).unwrap_or(""),
                    )?;
                    let edges = &panel
                        .polygon
                        .as_ref()
                        .ok_or("That piece has no outline points")?
                        .edges;
                    let point = |key: &str| -> Result<String, String> {
                        let k = args
                            .get(key)
                            .and_then(Value::as_u64)
                            .ok_or_else(|| format!("'{key}' is missing"))?
                            as usize;
                        edges
                            .get(k)
                            .cloned()
                            .ok_or_else(|| format!("{key} {k} is not a point of {}", panel.id))
                    };
                    pom::distance(&panel.id, &point("from_point")?, &point("to_point")?)
                };
                let tol = tolerance.unwrap_or(0.005);
                edit("Add measurement", move |g, _| {
                    g.add_measurement(&name, kind, tol).map(|_| ())
                })
            }
            "remove" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("'id' is missing")?
                    .to_owned();
                edit("Remove measurement", move |g, _| g.remove_measurement(&id))
            }
            "set_tolerance" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("'id' is missing")?
                    .to_owned();
                let tol = tolerance.ok_or("'tolerance_cm' is missing")?;
                edit("Measurement tolerance", move |g, _| {
                    g.measurement_mut(&id)
                        .ok_or_else(|| format!("No point of measure '{id}'"))?
                        .tolerance_m = tol;
                    Ok(())
                })
            }
            other => {
                return Err(format!(
                    "action '{other}': add, remove, set_tolerance or list"
                ));
            }
        };
        let before = serde_json::to_string(&self.project.template.grading).unwrap_or_default();
        self.apply_grading_change(change);
        if serde_json::to_string(&self.project.template.grading).unwrap_or_default() == before {
            return Err(format!("Nothing changed: {}", self.status));
        }
        Ok(ToolResult::json(
            &json!({"done": self.status, "points_of_measure": list(&self.project.template)}),
        ))
    }

    fn agent_measure(&mut self, args: &Value) -> Result<ToolResult, String> {
        use fashioncraft::measure3d;
        match args.get("what").and_then(Value::as_str) {
            Some("points") => {
                let panel = agent_ops::find_piece(
                    &self.project.template,
                    args.get("piece").and_then(Value::as_str).unwrap_or(""),
                )?;
                let points = &panel
                    .polygon
                    .as_ref()
                    .ok_or("That piece has no outline points")?
                    .points;
                let at = |key: &str| -> Result<DVec2, String> {
                    let k = args
                        .get(key)
                        .and_then(Value::as_u64)
                        .ok_or_else(|| format!("'{key}' is missing"))?
                        as usize;
                    points
                        .get(k)
                        .copied()
                        .ok_or_else(|| format!("{key} {k} is not a point of {}", panel.id))
                };
                let (a, b) = (at("from_point")?, at("to_point")?);
                Ok(ToolResult::json(&json!({
                    "piece": panel.id, "straight_cm": cm(a.distance(b)),
                    "dx_cm": cm(b.x - a.x), "dy_cm": cm(b.y - a.y),
                })))
            }
            Some("girth") => {
                let h = number(args, "height_cm").ok_or("'height_cm' is missing")? / 100.;
                let surface = &self.scene.collider.surface;
                let floor = surface
                    .vertices
                    .iter()
                    .map(|v| v.y)
                    .fold(f64::INFINITY, f64::min);
                let floor = if floor.is_finite() {
                    floor
                } else {
                    self.scene
                        .state
                        .x
                        .iter()
                        .map(|v| v.y)
                        .fold(f64::INFINITY, f64::min)
                };
                let mut axis = self.body_axis();
                axis.y = floor + h;
                let body = (!self.project.avatar_removed && !surface.vertices.is_empty())
                    .then(|| measure3d::girth(&surface.vertices, &surface.triangles, axis))
                    .flatten()
                    .map(|c| measure3d::path_length(&c.points, c.closed));
                let triangles: Vec<[usize; 3]> = self
                    .scene
                    .garment
                    .mesh
                    .triangles
                    .iter()
                    .map(|t| t.vertices)
                    .collect();
                // Pieces whose cut lies within the body's widest reach there (and a hand more)
                // count; sleeves on arms further out do not.
                let reach = (!self.project.avatar_removed && !surface.vertices.is_empty())
                    .then(|| measure3d::girth(&surface.vertices, &surface.triangles, axis))
                    .flatten()
                    .map(|c| {
                        c.points
                            .iter()
                            .map(|p| DVec2::new(p.x - axis.x, p.z - axis.z).length())
                            .fold(0f64, f64::max)
                    })
                    .map_or(0.4, |r| r * 1.6 + 0.05);
                let cloth =
                    agent_check::garment_girth(&self.scene.state.x, &triangles, axis, reach);
                Ok(ToolResult::json(&json!({
                    "height_cm": cm(h),
                    "body_cm": body.map(cm),
                    "garment_cm": cloth.map(cm),
                    "ease_cm": body.zip(cloth).map(|(b, g)| cm(g - b)),
                    "note": "Measured on the drape as it is now; simulate first for a fit reading",
                })))
            }
            _ => Err("what: girth or points".into()),
        }
    }

    /// Pressure the cloth puts on the body, by triangle, as the pressure map shows it.
    fn pressure_by_triangle(&self) -> Option<Vec<f64>> {
        use fashioncraft::contact::Collider;
        if self.project.avatar_removed || self.scene.collider.surface.vertices.is_empty() {
            return None;
        }
        let garment = &self.scene.garment;
        let x = &self.scene.state.x;
        if x.len() != garment.mesh.uv.len() {
            return None;
        }
        let mut normals = vec![DVec3::ZERO; x.len()];
        for t in &garment.mesh.triangles {
            let [a, b, c] = t.vertices;
            let n = (x[b] - x[a]).cross(x[c] - x[a]);
            for v in t.vertices {
                normals[v] += n;
            }
        }
        for n in &mut normals {
            *n = n.normalize_or_zero();
        }
        let tolerance = self.settings.contact.radius + 0.002;
        let collider = &*self.scene.collider;
        Some(
            garment
                .mesh
                .triangles
                .iter()
                .map(|t| {
                    let m = &garment.materials[t.material];
                    let touches = t
                        .vertices
                        .iter()
                        .any(|v| collider.penetration(x[*v], m.thickness + 2. * tolerance) > 0.);
                    if touches {
                        crate::render::membrane_pressure(x, t, m, t.vertices.map(|v| normals[v]))
                    } else {
                        0.
                    }
                })
                .collect(),
        )
    }

    pub(super) fn garment_check(&mut self) -> Value {
        let body_cm = if self.project.avatar_removed {
            None
        } else {
            self.avatar_body_cm().ok()
        };
        let body = (!self.project.avatar_removed).then_some(&*self.scene.collider);
        let live = self.live();
        // Prefer real 9-zone OGC BodyComfort when an avatar is present and the drape is simulated;
        // fall back to the membrane estimate only if OGC evaluation fails (e.g. penetrated drape).
        let comfort = if live.simulated
            && let Some(collider) = body.filter(|b| !b.surface.vertices.is_empty())
        {
            let trims = fashioncraft::body_comfort::trim_sites(
                &self.project.template,
                &self.scene.garment,
                &self.scene.state.x,
            );
            fashioncraft::body_comfort::evaluate_static(
                &self.scene.garment,
                &self.scene.state.x,
                &collider.surface,
                &self.settings.contact,
                &trims,
                true,
            )
            .ok()
        } else {
            None
        };
        let pressure = if comfort.is_none() {
            self.pressure_by_triangle()
        } else {
            None
        };
        let mut report = agent_check::check_with_comfort(
            &agent_check::Input {
                template: &self.project.template,
                live,
                v: &self.scene.state.v,
                body,
                pressure,
                body_cm,
            },
            comfort.as_ref(),
        );
        if let Some(problem) = self.simulation_problem() {
            if let Some(p) = report["problems"].as_array_mut() {
                p.retain(|w| !w.as_str().is_some_and(|w| w.starts_with("Simulation: ")));
                p.insert(
                    0,
                    json!(format!(
                        "The simulation is paused: {}. {}",
                        problem["error"].as_str().unwrap_or(""),
                        problem["what_to_do"].as_str().unwrap_or("")
                    )),
                );
            }
            report["ok"] = json!(false);
            report["simulation_paused"] = json!(true);
        }
        report
    }
}

pub(super) fn name_faces_in(
    garment: &fashioncraft::garment::CompiledGarment,
    x: &[DVec3],
    message: &str,
) -> String {
    let Some((_, after)) = message.split_once("between faces ") else {
        return message.to_owned();
    };
    let owner = |face: usize| {
        garment
            .panels
            .iter()
            .find(|p| p.triangles.contains(&face))
            .map_or_else(|| "the avatar".to_owned(), |p| p.id.clone())
    };
    let faces: Vec<usize> = after
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|w| w.parse().ok())
        .collect();
    let at = |face: usize| {
        garment
            .mesh
            .triangles
            .get(face)
            .map(|t| {
                let c = t.vertices.iter().map(|v| x[*v]).sum::<DVec3>() / 3.;
                let uv = t
                    .vertices
                    .iter()
                    .map(|v| garment.mesh.uv[*v])
                    .sum::<DVec2>()
                    / 3.;
                format!(
                    " (at ({:.1}, {:.1}) cm on the piece, {:.0} cm up)",
                    uv.x * 100.,
                    uv.y * 100.,
                    c.y * 100.
                )
            })
            .unwrap_or_default()
    };
    match faces[..] {
        [a, b, ..] => format!(
            "{message}: {}{} touches {}{}",
            owner(a),
            at(a),
            owner(b),
            at(b)
        ),
        _ => message.to_owned(),
    }
}

fn relay_hanging_on_state(
    template: &fashioncraft::garment::GarmentTemplate,
    garment: &std::sync::Arc<fashioncraft::garment::CompiledGarment>,
    state: &mut fashioncraft::model::State,
    collider: &fashioncraft::avatar::MeshCollider,
    avatar_removed: bool,
    contact_radius: f64,
    axis: DVec3,
) -> bool {
    let lays = agent_build::hanging_details(template);
    if lays.is_empty() {
        return false;
    }
    let body = &collider.surface;
    let active_collider = (!avatar_removed && !body.vertices.is_empty()).then_some(collider);
    let base = contact_radius * 2. + 0.002;
    for clearance in [base, 2. * base, 4. * base] {
        let mut candidate = state.clone();
        for lay in &lays {
            let placed = agent_build::lay_with_collider(
                garment,
                &candidate.x,
                lay,
                clearance,
                axis,
                active_collider,
            );
            for (v, p) in placed {
                if v < candidate.x.len() {
                    candidate.x[v] = p;
                    candidate.v[v] = DVec3::ZERO;
                }
            }
        }
        if fashioncraft::vbd::VbdSolver::new(garment.clone(), Some(body), &candidate).is_ok() {
            *state = candidate;
            return true;
        }
    }
    false
}

/// Compile a reset copy of `project` (`state = None`), re-lay any hanging details, and run one
/// bounded `separate_for_ogc(&[])` pass if needed without mutating any live [`Atelier`] state.
/// Returns `Ok((reset_project, scene))` only if `VbdSolver::new` starts cleanly; otherwise returns
/// the named conflict error with zero side effects on the caller's history, selection, or drape.
pub(super) fn preflight_reset_project(
    project: &FittingProject,
    contact_radius: f64,
) -> Result<(FittingProject, FittingScene), String> {
    use fashioncraft::garment::sdf_arrange::{self, ArrangeOptions};
    let mut reset_project = project.clone();
    reset_project.state = None;
    reset_project.mesh_signature = None;
    reset_project.prearrange = false;
    let mut scene = reset_project.compile()?;
    let surface = &scene.collider.surface;
    let active_collider =
        (!reset_project.avatar_removed && !surface.vertices.is_empty()).then_some(&*scene.collider);
    let axis = if surface.vertices.is_empty() || reset_project.avatar_removed {
        scene.state.x.iter().sum::<DVec3>() / scene.state.x.len().max(1) as f64
    } else {
        surface.vertices.iter().sum::<DVec3>() / surface.vertices.len() as f64
    };
    let _ = relay_hanging_on_state(
        &reset_project.template,
        &scene.garment,
        &mut scene.state,
        &scene.collider,
        reset_project.avatar_removed,
        contact_radius,
        axis,
    );
    if fashioncraft::vbd::VbdSolver::new(scene.garment.clone(), Some(surface), &scene.state)
        .is_err()
    {
        let mut opts = ArrangeOptions::from_contact_radius(contact_radius);
        opts.max_wall_time = Some(Duration::from_millis(1500));
        if let Ok(report) = sdf_arrange::separate_for_ogc(
            &reset_project.template,
            &scene.garment,
            &mut scene.state,
            active_collider,
            &[],
            opts,
        ) && report.cleared
        {
            scene.state.v.fill(DVec3::ZERO);
        }
    }
    match fashioncraft::vbd::VbdSolver::new(scene.garment.clone(), Some(surface), &scene.state) {
        Ok(_) => Ok((reset_project, scene)),
        Err(e) => Err(name_faces_in(&scene.garment, &scene.state.x, &e)),
    }
}

/// Apply numeric, projection, and framing parameters from MCP `camera` arguments after any named
/// `view` preset has been applied. When `frame` is `true`, recomputes `camera.target` and
/// `camera.distance` immediately from `frame_points` (preferred) or `scene_bounds` using
/// [`super::view_controls::frame_points_in_view`]; explicit `target_cm` or `distance_cm` in the same
/// call override the framed values. Returns `Some(fov_degrees)` when `fov_degrees` was updated.
fn apply_camera_overrides(
    camera: &mut fashioncraft::render::Camera,
    args: &Value,
    frame_points: &[glam::Vec3],
    scene_bounds: Option<(glam::Vec3, glam::Vec3)>,
    viewport_rect: egui::Rect,
) -> Option<f32> {
    if let Some(v) = number(args, "yaw_degrees") {
        camera.yaw = (v.rem_euclid(360.) as f32).to_radians();
    }
    if let Some(v) = number(args, "pitch_degrees") {
        camera.pitch = (v.clamp(-89.9, 89.9) as f32).to_radians();
    }
    let mut updated_fov = None;
    if let Some(v) = number(args, "fov_degrees") {
        camera.fov_degrees = (v as f32).clamp(10., 120.);
        updated_fov = Some(camera.fov_degrees);
    }
    if let Some(o) = args.get("orthographic").and_then(Value::as_bool) {
        camera.orthographic = o;
    }
    let explicit_distance = number(args, "distance_cm");
    let explicit_target = triple(args.get("target_cm"));
    if args.get("frame").and_then(Value::as_bool) == Some(true) {
        if !frame_points.is_empty() {
            super::view_controls::frame_points_in_view(camera, frame_points, viewport_rect, false);
        } else if let Some((lo, hi)) = scene_bounds {
            let mut corners = Vec::with_capacity(8);
            for sx in [lo.x, hi.x] {
                for sy in [lo.y, hi.y] {
                    for sz in [lo.z, hi.z] {
                        corners.push(glam::Vec3::new(sx, sy, sz));
                    }
                }
            }
            super::view_controls::frame_points_in_view(camera, &corners, viewport_rect, false);
        }
    }
    if let Some(v) = explicit_distance {
        camera.distance = ((v / 100.) as f32).clamp(0.15, 30.);
        camera.pending_frame = None;
    }
    if let Some(t) = explicit_target {
        camera.target = glam::Vec3::new(t.x as f32, t.y as f32, t.z as f32);
        camera.pending_frame = None;
    }
    updated_fov
}

#[cfg(test)]
mod tests {
    use super::{
        apply_camera_overrides, classify_simulation_problem, command_target_panels,
        preflight_reset_project,
    };
    use fashioncraft::{
        authoring::Command,
        fitting::FittingProject,
        garment::presets::GarmentKind,
        render::{Camera, PresetView},
    };
    use glam::{DVec2, DVec3, Vec3};
    use serde_json::json;
    use std::path::PathBuf;

    #[test]
    fn simulation_problem_distinguishes_initial_intersection_from_mid_drape_unresolved() {
        let mid_drape = classify_simulation_problem(
            "OGC separation is numerically unresolved; state unchanged. Inspect or rearrange the touching region",
            false,
            "OGC separation is numerically unresolved; state unchanged. Inspect or rearrange the touching region".into(),
        );
        let hint = mid_drape["what_to_do"].as_str().unwrap();
        assert!(
            !hint.contains("Cloth starts inside other cloth"),
            "mid-drape unresolved with clear start must not falsely blame initial intersection: {hint}"
        );
        assert!(
            hint.contains("do not need simulation.reset"),
            "mid-drape unresolved should advise against unnecessary simulation.reset: {hint}"
        );

        let initial = classify_simulation_problem(
            "OGC initial intersection between faces 3 and 2139",
            true,
            "OGC initial intersection between faces 3 and 2139: front-right touches panel_1".into(),
        );
        assert!(
            initial["what_to_do"]
                .as_str()
                .unwrap()
                .contains("Cloth starts inside other cloth")
        );
    }

    #[test]
    fn preflight_reset_project_validates_without_mutating_source_project() {
        let mannequin =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
        let ok_proj = FittingProject::basic(GarmentKind::Tshirt, 2, mannequin.clone());
        let (_, scene) = match preflight_reset_project(&ok_proj, 0.003) {
            Ok(res) => res,
            Err(e) => panic!("valid tshirt reset should pass preflight: {e}"),
        };
        assert_eq!(scene.garment.panels.len(), ok_proj.template.panels.len());

        // Pin two polygon panels overlapping at an angle so VbdSolver::new rejects reset
        // cleanly without mutating `bad_proj`.
        let mut bad_proj = FittingProject::basic(GarmentKind::Tshirt, 2, mannequin);
        bad_proj.avatar_removed = true;
        let poly_pts = bad_proj.template.panels[0]
            .polygon
            .as_ref()
            .expect("tshirt panel has polygon")
            .points
            .clone();
        bad_proj.template.panels[0].pin_points = poly_pts.clone();
        let mut dup = bad_proj.template.panels[0].clone();
        dup.id = "overlap-pinned".into();
        dup.pin_points = poly_pts.clone();
        let c_uv = poly_pts.iter().copied().sum::<DVec2>() / (poly_pts.len() as f64);
        let local_c = DVec3::new(c_uv.x, -c_uv.y, 0.0);
        let world_c = dup.placement.transform(local_c);
        dup.placement.rotation_degrees.y += 30.0;
        dup.placement.translation = world_c - dup.placement.rotation() * local_c;
        bad_proj.template.panels.push(dup);
        let before_json = serde_json::to_value(&bad_proj).unwrap();
        let err = match preflight_reset_project(&bad_proj, 0.003) {
            Ok(_) => panic!("pinned overlapping panels must be rejected cleanly by preflight"),
            Err(e) => e,
        };
        assert!(
            (err.contains("touches") || err.contains("intersection"))
                && err.contains("overlap-pinned"),
            "unexpected preflight error message: {err}"
        );
        assert_eq!(serde_json::to_value(&bad_proj).unwrap(), before_json);
    }

    #[test]
    fn camera_frame_recomputes_target_and_distance_and_honors_explicit_overrides() {
        let mut camera = Camera::new(0.2, 0.1, 0.45, Vec3::new(-0.14, 1.05, 0.13));
        camera.pending_frame = Some((Vec3::new(9.0, 9.0, 9.0), 0.1));
        let bounds = Some((Vec3::new(-0.35, 0.0, -0.20), Vec3::new(0.35, 1.72, 0.20)));
        let rect = eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(1280., 960.),
        );

        camera.apply_preset(PresetView::Back);
        apply_camera_overrides(
            &mut camera,
            &json!({"view": "back", "frame": true}),
            &[],
            bounds,
            rect,
        );
        assert!(camera.pending_frame.is_none());
        let expected_center = Vec3::new(0.0, 0.86, 0.0);
        assert!(
            camera.target.distance(expected_center) < 1e-5,
            "frame: true must replace stale close-up target with scene center: {:?}",
            camera.target
        );
        assert!(
            camera.distance > 1.5,
            "frame: true must recompute full-scene distance: {}",
            camera.distance
        );

        // Explicit target_cm in the same call overrides the framed target.
        apply_camera_overrides(
            &mut camera,
            &json!({"view": "back", "frame": true, "target_cm": [12.0, 95.0, -5.0]}),
            &[],
            bounds,
            rect,
        );
        assert!(camera.target.distance(Vec3::new(0.12, 0.95, -0.05)) < 1e-5);
        assert!(camera.distance > 1.5);

        // Explicit distance_cm overrides the framed distance while still updating target.
        apply_camera_overrides(
            &mut camera,
            &json!({"frame": true, "distance_cm": 140.0}),
            &[],
            bounds,
            rect,
        );
        assert!(camera.target.distance(expected_center) < 1e-5);
        assert!((camera.distance - 1.40).abs() < 1e-5);

        // Verify MCP `camera` tool schema documents the verified pitch_degrees sign and frame behavior.
        let camera_tool = fashioncraft::agent::tools()
            .into_iter()
            .find(|t| t.name == "camera")
            .expect("camera tool listed");
        let pitch_desc = camera_tool.input_schema["properties"]["pitch_degrees"]["description"]
            .as_str()
            .expect("pitch_degrees description");
        assert!(pitch_desc.contains("downward from above"));
        assert!(pitch_desc.contains("upward from below"));
        let frame_desc = camera_tool.input_schema["properties"]["frame"]["description"]
            .as_str()
            .expect("frame description");
        assert!(frame_desc.contains("target_cm"));
    }

    #[test]
    fn command_target_panels_extracts_internal_polygon_panel() {
        let cmd = Command::InternalPolygon {
            panel: "bodice-front-right".into(),
            points: vec![
                DVec2::new(0.1, 0.1),
                DVec2::new(0.2, 0.1),
                DVec2::new(0.15, 0.2),
            ],
            tangents: vec![],
        };
        assert_eq!(command_target_panels(&cmd), vec!["bodice-front-right"]);
    }
}
