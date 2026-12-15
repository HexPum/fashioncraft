//! What each agent tool does in the window (`fashioncraft::agent::tools` describes them). They
//! run on the interface thread through the same commands as the menus, so every change is
//! undoable and shows on screen as it happens.
use super::agent_hub::Pending;
use super::*;
use fashioncraft::agent::{Content, ToolResult};
use fashioncraft::agent_ops::{self, Live};
use fashioncraft::authoring::Command;
use fashioncraft::garment::seam::{BoundaryRef, Side};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Marks the agent's screenshot among the window's screenshots.
struct AgentShot;

/// Transient implicit seam stiffness ramp (`0.25 -> 0.60 -> 1.00`) used when a simulation starts
/// with large open seam gaps (> 5 cm). Scales `CompiledSeam.stiffness` inside the existing
/// implicit sewing objective and always restores `1.0` before the rest check.
#[derive(Clone)]
struct SeamRamp {
    base_stiffnesses: Vec<f64>,
    ramped_mask: Vec<bool>,
    start_time: f64,
    stage: usize,
    budget_s: f64,
}

fn seam_ramp_id() -> egui::Id {
    egui::Id::new("agent.seam_ramp")
}

fn centimetres(v: f64) -> f64 {
    (v * 1000.).round() / 10.
}

/// simulate without seconds runs at most this long, stopping sooner once the cloth is at rest.
const SETTLE_CAP_SECONDS: f64 = 30.;
/// …but not before this: a drape starts at rest before it falls.
const SETTLE_MIN_SECONDS: f64 = 3.;

impl Atelier {
    /// Starts tool `name`. Most finish at once; a simulation or a screenshot finishes over
    /// later frames (the `Err` is what it waits for).
    pub(super) fn begin_tool(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        args: &Value,
    ) -> Result<ToolResult, Pending> {
        // While cloth starts inside cloth the simulation cannot run: clearing that comes first.
        if let Some(refusal) = self.refuse_while_blocked(name) {
            return Ok(ToolResult::error(refusal));
        }
        let result = match name {
            "scene_summary" => Ok(ToolResult::json(&self.agent_scene_summary(ctx, args))),
            "piece_detail" => agent_ops::piece_detail(
                &self.project.template,
                args.get("piece").and_then(Value::as_str).unwrap_or(""),
            )
            .map(|v| ToolResult::json(&v)),
            "select" => self.agent_select(args).map(|v| ToolResult::json(&v)),
            "command_list" => Ok(ToolResult::json(
                &self.command_list(
                    args.get("query").and_then(Value::as_str).unwrap_or(""),
                    args.get("include_interactive")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                ),
            )),
            "command_run" => self.agent_command(ctx, args),
            "create_piece"
            | "move_points"
            | "set_segment_length"
            | "add_point"
            | "add_dart"
            | "add_pleats"
            | "piece_edit"
            | "sew"
            | "seam_edit"
            | "set_fabric_parameters" => self.agent_plan(name, args),
            "place_piece" => self.agent_place_piece(args),
            "open_attachment" => self.agent_open_attachment(ctx, args),
            "set_avatar" => self.agent_avatar(args),
            "grading" => self.agent_grading(args),
            "render" => match self.agent_render(args) {
                Ok(pending) => return Err(pending),
                Err(e) => Err(e),
            },
            "draft_garment" => {
                let overrides: std::collections::BTreeMap<String, f64> = args
                    .get("measurements_cm")
                    .and_then(Value::as_object)
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                            .collect()
                    })
                    .unwrap_or_default();
                let from_avatar = args
                    .get("from_avatar")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let kind = args.get("kind").and_then(Value::as_str).unwrap_or("");
                // Worn over what is there unless replacing is asked for.
                let add = args.get("mode").and_then(Value::as_str) != Some("replace")
                    && !self.project.template.panels.is_empty();
                let clear_before = self.blocker().is_none();
                let sigs_before = self.snapshot_panel_signatures();
                self.agent_draft(kind, from_avatar, &overrides, add)
                    .and_then(|text| {
                        if add {
                            let added_panels = self.changed_panels_since(&sigs_before);
                            self.guard_change_for(clear_before, true, &added_panels)?;
                        } else {
                            self.agent_spread_board();
                        }
                        Ok(text)
                    })
                    .map(ToolResult::text)
            }
            "garment_spec" => {
                let mut fields = args.as_object().cloned().unwrap_or_default();
                let mode = fields.remove("mode");
                match serde_json::from_value::<fashioncraft::garment_spec::GarmentSpec>(
                    Value::Object(fields),
                ) {
                    Err(e) => Err(format!("The garment spec: {e}")),
                    Ok(spec) => {
                        // Worn over what is there unless replacing is asked for.
                        let add = mode.as_ref().and_then(Value::as_str) != Some("replace")
                            && !self.project.template.panels.is_empty();
                        let clear_before = self.blocker().is_none();
                        let sigs_before = self.snapshot_panel_signatures();
                        let built = self.agent_spec(&spec, add).and_then(|text| {
                            if add {
                                let added_panels = self.changed_panels_since(&sigs_before);
                                self.guard_change_for(clear_before, true, &added_panels)?;
                            } else {
                                self.agent_spread_board();
                            }
                            Ok(text)
                        });
                        match built {
                            Err(e) => Err(e),
                            Ok(text) => {
                                // Simulated until it settles, the check with it.
                                if !self.playing {
                                    self.begin_seam_ramp(ctx, SETTLE_CAP_SECONDS);
                                    self.invoke_command(commands::CommandId::ToggleSimulation, ctx);
                                }
                                if self.playing {
                                    return Err(Pending::Simulate {
                                        until: Instant::now()
                                            + Duration::from_secs_f64(SETTLE_CAP_SECONDS),
                                        seconds: SETTLE_CAP_SECONDS,
                                        settle: true,
                                        started: Instant::now(),
                                        built: Some(text),
                                    });
                                }
                                self.restore_seam_ramp(ctx);
                                Ok(ToolResult::text(format!(
                                    "{text}. The simulation did not start: {}",
                                    self.status
                                )))
                            }
                        }
                    }
                }
            }
            "set_fabric" => self.agent_fabric(args),
            "set_color" => self.agent_color(args),
            "simulate" => {
                let settle = args.get("until_settled").and_then(Value::as_bool) != Some(false);
                let seconds = args
                    .get("seconds")
                    .and_then(Value::as_f64)
                    .unwrap_or(if settle { SETTLE_CAP_SECONDS } else { 5. })
                    .clamp(0.5, 60.);
                if !self.playing {
                    self.begin_seam_ramp(ctx, seconds);
                    self.invoke_command(commands::CommandId::ToggleSimulation, ctx);
                }
                if !self.playing {
                    self.restore_seam_ramp(ctx);
                    Err(match self.simulation_problem() {
                        Some(problem) => format!(
                            "The simulation did not start: {}. {}",
                            problem["error"].as_str().unwrap_or(&self.status),
                            problem["what_to_do"].as_str().unwrap_or("")
                        ),
                        None => format!("The simulation did not start: {}", self.status),
                    })
                } else {
                    return Err(Pending::Simulate {
                        until: Instant::now() + Duration::from_secs_f64(seconds),
                        seconds,
                        settle,
                        started: Instant::now(),
                        built: None,
                    });
                }
            }
            "screenshot" => {
                let whole_window = args.get("area").and_then(Value::as_str) == Some("window");
                if !whole_window {
                    // Drawn for the purpose: the window's state does not matter.
                    self.view_picture(ctx)
                } else if ctx.input(|i| i.viewport().visible() == Some(false)) {
                    Err(
                        "The FashionCraft window is minimised or covered, so the whole \
                             window cannot be captured: bring it to the front, or take the 3D \
                             view (area 3d), which works either way"
                            .to_owned(),
                    )
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                        AgentShot,
                    )));
                    return Err(Pending::Screenshot {
                        asked: Instant::now(),
                        whole_window,
                    });
                }
            }
            "size_chart" => Ok(ToolResult::json(&self.size_chart())),
            "save_project" => self.agent_save(ctx, args),
            "export_garment" => self.agent_export(ctx, args),
            other => return self.begin_base_tool(ctx, other, args),
        };
        Ok(result.unwrap_or_else(ToolResult::error))
    }

    /// Finishes a call started in an earlier frame, or None while it still waits.
    pub(super) fn continue_tool(
        &mut self,
        ctx: &egui::Context,
        pending: &mut Pending,
    ) -> Option<ToolResult> {
        match pending {
            Pending::Base(base) => self.continue_base_tool(ctx, base),
            Pending::Simulate {
                until,
                seconds,
                settle,
                started,
                built,
            } => {
                let ramp_done = self.step_seam_ramp(ctx, *started);
                // With settle, it stops once the cloth has come to rest, after a first few
                // seconds (a drape starts still before it falls) and only once any seam stiffness
                // ramp has returned to 1.0.
                let rested = ramp_done
                    && *settle
                    && started.elapsed() >= Duration::from_secs_f64(SETTLE_MIN_SECONDS)
                    && self.cloth_at_rest();
                if Instant::now() < *until && self.playing && !rested {
                    return None;
                }
                if self.playing {
                    self.invoke_command(commands::CommandId::ToggleSimulation, ctx);
                }
                self.restore_seam_ramp(ctx);
                let ran = started.elapsed().as_secs_f64();
                let summary = self.scene_summary();
                let problem = self.simulation_problem();
                // Every seam's figures would make each simulation long: the count and the open
                // ones say what matters (scene_summary has the rest).
                let seams = summary["seams"].as_array().cloned().unwrap_or_default();
                let open: Vec<Value> = seams
                    .iter()
                    .filter(|s| s["closed"] == json!(false) && s["active"] != json!(false))
                    .map(
                        |s| json!({"id": s["id"], "a": s["a"], "b": s["b"], "gap_mm": s["gap_mm"]}),
                    )
                    .collect();
                // The check comes with it: simulate, then check_garment, was two calls each time.
                let check = (problem.is_none())
                    .then(|| fashioncraft::agent_check::brief(&self.garment_check()));
                let ok = check.as_ref().is_some_and(|c| c["ok"] == json!(true));
                let mut answer = json!({
                    "simulated_seconds_of_wall_clock": (ran * 10.).round() / 10.,
                    "stopped": if rested { "at rest" } else { "after the seconds given" },
                    "problem": problem,
                    "garment": summary["garment"],
                    "seams": {"total": seams.len(), "closed": seams.len() - open.len(), "open": open},
                    "warnings": self.simulate_warnings(&summary),
                    "check": check,
                    "status": self.status,
                    "next": if ok {
                        "The check is ok: nothing to fix"
                    } else {
                        "Fix what check lists, then simulate again; check_garment with details \
                         true gives every number, with view a picture"
                    },
                });
                if let Some(text) = built.take() {
                    // What was built comes first; then look at it before correcting.
                    answer["built"] = json!(text);
                    answer["next"] = json!(if ok {
                        "Built and checked. Take a screenshot to compare it with what was asked; \
                         correct only what differs, two or three changes at most"
                    } else {
                        "Built. Fix what check lists, or take a screenshot to compare it with \
                         what was asked; two or three corrections at most, then simulate"
                    });
                }
                let mut result = ToolResult::json(&answer);
                let _ = seconds;
                // A paused simulation is a failure the agent must deal with first.
                result.is_error = problem.is_some();
                Some(result)
            }
            Pending::Screenshot {
                asked,
                whole_window,
            } => {
                let shot = ctx.input(|i| {
                    i.events.iter().find_map(|event| match event {
                        egui::Event::Screenshot {
                            user_data, image, ..
                        } if user_data
                            .data
                            .as_ref()
                            .is_some_and(|d| d.downcast_ref::<AgentShot>().is_some()) =>
                        {
                            Some(image.clone())
                        }
                        _ => None,
                    })
                });
                let Some(image) = shot else {
                    return (asked.elapsed() > Duration::from_secs(10)).then(|| {
                        ToolResult::error("No screenshot came back: is the window minimised?")
                    });
                };
                Some(
                    self.screenshot_result(ctx, &image, *whole_window)
                        .unwrap_or_else(ToolResult::error),
                )
            }
            Pending::Render {
                started,
                until,
                path,
                saved,
                was_open,
            } => {
                let Some(asked) = *saved else {
                    if Instant::now() < *until {
                        return None;
                    }
                    if !self.render_running() || self.render_samples() == 0 {
                        // The render may take a while to receive the scene and start.
                        return (started.elapsed() > *until - *started + Duration::from_secs(30))
                            .then(|| {
                                ToolResult::error(
                                    "The photoreal render did not start: the GPU may not support it",
                                )
                            });
                    }
                    self.save_render(path.clone());
                    *saved = Some(Instant::now());
                    return None;
                };
                let written = std::fs::metadata(&*path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| {
                        t + Duration::from_secs(1) >= std::time::SystemTime::now() - asked.elapsed()
                    });
                if !written {
                    return (asked.elapsed() > Duration::from_secs(30))
                        .then(|| ToolResult::error("The render's image was not written"));
                }
                let samples = self.render_samples();
                if !*was_open {
                    self.authoring.render.open = false;
                }
                Some(ToolResult::text(format!(
                    "Rendered {samples} samples per pixel and saved {}",
                    path.display()
                )))
            }
        }
    }

    /// A window screenshot as a tool result: the whole window, or the 3D view's part of it.
    pub(super) fn screenshot_result(
        &self,
        ctx: &egui::Context,
        image: &egui::ColorImage,
        whole_window: bool,
    ) -> Result<ToolResult, String> {
        let pixels_per_point = ctx.pixels_per_point();
        let view = if whole_window {
            image.clone()
        } else {
            let rect = self
                .authoring
                .selection
                .garment_rect
                .and_then(|r| super::board_media::capture_rect(r, image.size, pixels_per_point))
                .ok_or("The 3D view is not on screen")?;
            image.region(&rect, Some(pixels_per_point))
        };
        let pixels: Vec<u8> = view.pixels.iter().flat_map(|p| p.to_array()).collect();
        let picture = image::RgbaImage::from_raw(view.size[0] as u32, view.size[1] as u32, pixels)
            .ok_or("The screenshot has the wrong size")?;
        picture_result(picture, whole_window)
    }

    /// The 3D view as a picture, drawn for the purpose into the 3D view's own texture: it needs
    /// no frame on screen, so it works with the window minimised or covered, or with the 3D
    /// view hidden by the layout. The view's size when it is on screen (else 1280 × 960), at
    /// most 1280 pixels a side; without the marks egui paints over the view.
    pub(super) fn view_picture(&mut self, ctx: &egui::Context) -> Result<ToolResult, String> {
        let mut size = self
            .authoring
            .selection
            .garment_rect
            .map(|r| r.size() * ctx.pixels_per_point())
            .filter(|s| s.x >= 64. && s.y >= 64.)
            .unwrap_or(egui::vec2(1280., 960.));
        let longest = size.x.max(size.y);
        if longest > 1280. {
            size *= 1280. / longest;
        }
        // A camera move that waits for the view's shape (framing the garment) is made now.
        self.camera
            .apply_pending_frame(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        let (_, live) = self.draw_3d(ctx, size);
        if let Some(live) = live {
            self.scene.state = live;
        }
        let (pixels, [width, height]) = self.viewport.pixels()?;
        let picture = image::RgbaImage::from_raw(width, height, pixels)
            .ok_or("The 3D view's picture has the wrong size")?;
        picture_result(picture, false)
    }

    /// The drape as it stands: seam gaps mean something once the cloth has left its layout.
    pub(super) fn live(&self) -> Live<'_> {
        let x = &self.scene.state.x;
        let laid = &self.scene.garment.initial_state.x;
        let simulated =
            x.len() == laid.len() && x.iter().zip(laid).any(|(a, b)| a.distance(*b) > 0.002);
        Live {
            garment: &self.scene.garment,
            x,
            simulated,
        }
    }

    fn selection_json(&self) -> Value {
        let a = &self.authoring;
        json!({
            "pieces": self.selected_panels(),
            "segment": a.edge.as_ref().map(|e| format!("{}.{}", e.panel, e.edge.as_deref().unwrap_or("?"))),
            "point": a.anchor.as_ref().map(|(p, k)| json!({"piece": p, "point": k})),
            "points": a.board.point_selections(),
            "seam": a.selection.seam,
        })
    }

    fn apply_seam_ramp_scale(
        &mut self,
        ctx: &egui::Context,
        base: &[f64],
        mask: &[bool],
        scale: f64,
    ) {
        if self.scene.garment.seams.len() != base.len() {
            return;
        }
        self.scene.garment = std::sync::Arc::new(
            fashioncraft::garment::sdf_arrange::scale_masked_garment_seams(
                &self.scene.garment,
                base,
                mask,
                scale,
            ),
        );
        self.generation += 1;
        if self.playing {
            let _ = self.submit(ctx, false);
        }
    }

    fn begin_seam_ramp(&mut self, ctx: &egui::Context, budget_s: f64) {
        ctx.data_mut(|d| d.remove::<SeamRamp>(seam_ramp_id()));
        let ramped_mask = fashioncraft::garment::sdf_arrange::open_seam_mask(
            &self.scene.garment,
            &self.scene.state.x,
        );
        if !ramped_mask.iter().any(|&b| b) {
            return;
        }
        let base_stiffnesses: Vec<f64> = self
            .scene
            .garment
            .seams
            .iter()
            .map(|s| s.stiffness)
            .collect();
        let (stage, scale) = fashioncraft::garment::sdf_arrange::seam_ramp_stage(0.0, budget_s);
        ctx.data_mut(|d| {
            d.insert_temp(
                seam_ramp_id(),
                SeamRamp {
                    base_stiffnesses: base_stiffnesses.clone(),
                    ramped_mask: ramped_mask.clone(),
                    start_time: self.scene.state.time,
                    stage,
                    budget_s,
                },
            );
        });
        self.apply_seam_ramp_scale(ctx, &base_stiffnesses, &ramped_mask, scale);
    }

    fn step_seam_ramp(&mut self, ctx: &egui::Context, started: Instant) -> bool {
        let Some(mut ramp) = ctx.data(|d| d.get_temp::<SeamRamp>(seam_ramp_id())) else {
            return true;
        };
        if self.scene.garment.seams.len() != ramp.base_stiffnesses.len() {
            ctx.data_mut(|d| d.remove::<SeamRamp>(seam_ramp_id()));
            return true;
        }
        let sim_elapsed = (self.scene.state.time - ramp.start_time).max(0.0);
        let effective_elapsed = if sim_elapsed > 0.0 {
            sim_elapsed
        } else if started.elapsed().as_secs_f64() > 2.0 {
            started.elapsed().as_secs_f64()
        } else {
            0.0
        };
        let (next_stage, scale) =
            fashioncraft::garment::sdf_arrange::seam_ramp_stage(effective_elapsed, ramp.budget_s);
        let final_stage = fashioncraft::garment::sdf_arrange::SEAM_RAMP_STAGES.len() - 1;
        if next_stage > ramp.stage {
            ramp.stage = next_stage;
            self.apply_seam_ramp_scale(ctx, &ramp.base_stiffnesses, &ramp.ramped_mask, scale);
            if next_stage >= final_stage {
                ctx.data_mut(|d| d.remove::<SeamRamp>(seam_ramp_id()));
                return true;
            }
            ctx.data_mut(|d| d.insert_temp(seam_ramp_id(), ramp));
            return false;
        }
        ramp.stage >= final_stage
    }

    fn restore_seam_ramp(&mut self, ctx: &egui::Context) {
        let ramp = ctx.data_mut(|d| {
            let saved = d.get_temp::<SeamRamp>(seam_ramp_id());
            d.remove::<SeamRamp>(seam_ramp_id());
            saved
        });
        if let Some(ramp) = ramp {
            self.apply_seam_ramp_scale(ctx, &ramp.base_stiffnesses, &ramp.ramped_mask, 1.0);
        }
    }

    /// Whether the cloth has come to rest, as check_garment judges it: its points slower than
    /// [`agent_check::SETTLED_RMS_SPEED`] on average and [`agent_check::SETTLED_MAX_SPEED`] at
    /// most.
    fn cloth_at_rest(&self) -> bool {
        let v = &self.scene.state.v;
        if v.is_empty() {
            return false;
        }
        let (sum, max) = v.iter().fold((0., 0f64), |(sum, max), v| {
            let s2 = v.length_squared();
            (sum + s2, max.max(s2))
        });
        (sum / v.len() as f64).sqrt() < fashioncraft::agent_check::SETTLED_RMS_SPEED
            && max.sqrt() < fashioncraft::agent_check::SETTLED_MAX_SPEED
    }

    pub(super) fn scene_summary(&mut self) -> Value {
        let avatar = if self.project.avatar_removed {
            json!({"present": false})
        } else {
            let body = self.avatar_body_cm().map(|v| {
                super::avatar_shape_ui::BODY_FIELDS
                    .iter()
                    .zip(v)
                    .map(|(k, v)| ((*k).to_owned(), json!(v)))
                    .collect::<serde_json::Map<_, _>>()
            });
            let surface = &self.scene.collider.surface.vertices;
            let height = surface
                .iter()
                .map(|v| v.y)
                .fold(f64::NEG_INFINITY, f64::max)
                - surface.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
            json!({
                "present": true,
                "file": self.project.avatar_path.file_name().map(|n| n.to_string_lossy()),
                "height_cm": if height.is_finite() { centimetres(height) } else { 0. },
                "measurements_cm": body.as_ref().ok(),
                "measurements_note": body.err(),
                "posed": self.project.avatar_pose.as_ref().is_some_and(|p| !p.pose.is_empty()),
                // Counts: the names are fixed lists (set_avatar, set_pose and set_fabric give
                // theirs as options); scene_summary with lists true names them.
                "arrangement_points": self.arrangement_anchor_ids().len(),
                "library_presets": fashioncraft::agent::avatar_preset_ids().len(),
                "pose_presets": fashioncraft::avatar_rig::PRESETS.len(),
            })
        };
        let template = &self.project.template;
        let live = self.live();
        let x = live.x;
        let garment = if x.is_empty() {
            Value::Null
        } else {
            let (mut low, mut high, mut sum) = (f64::INFINITY, f64::NEG_INFINITY, 0.);
            for p in x {
                low = low.min(p.y);
                high = high.max(p.y);
                sum += p.y;
            }
            json!({
                "lowest_cm": centimetres(low),
                "highest_cm": centimetres(high),
                "centre_height_cm": centimetres(sum / x.len() as f64),
                "draped": live.simulated,
            })
        };
        let mut warnings = agent_ops::warnings(template, Some(&live));
        if let Some(e) = &self.simulation_error {
            warnings.push(format!("Simulation: {e}"));
        }
        // Where each piece is now: the middle of its cloth (a placement's position is a corner
        // of the piece, which says little about where it hangs).
        let mut pieces = agent_ops::describe_pieces(template);
        for piece in &mut pieces {
            if let Some(range) = live
                .garment
                .panels
                .iter()
                .find(|p| piece["id"] == json!(p.id))
                .filter(|r| r.vertices.end <= x.len() && !r.vertices.is_empty())
            {
                let c = range.vertices.clone().map(|v| x[v]).sum::<glam::DVec3>()
                    / range.vertices.len() as f64;
                piece["centre_3d_cm"] =
                    json!([centimetres(c.x), centimetres(c.y), centimetres(c.z)]);
            }
        }
        json!({
            "garment_name": template.name,
            "pieces": pieces,
            "seams": agent_ops::describe_seams(template, Some(&live)),
            "fabrics": agent_ops::describe_fabrics(template),
            "avatar": avatar,
            "sizes": agent_ops::describe_grading(template),
            "selection": self.selection_json(),
            "warnings": warnings,
            "garment": garment,
            "simulation_running": self.playing,
            "unsaved_changes": self.document.dirty,
            "can_undo": self.authoring.history.can_undo(),
            "fabric_presets": fashioncraft::fabrics::PRESETS.len(),
            "units": "cm; 2D board coordinates: x right, y down",
        })
    }

    fn command_list(&self, query: &str, include_interactive: bool) -> Value {
        use commands::AgentUse;
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let context = self.command_context();
        let mut hidden = 0;
        let commands: Vec<Value> = commands::REGISTRY
            .iter()
            .filter(|d| {
                let text = format!("{} {}", d.key, d.label).to_lowercase();
                words.iter().all(|w| text.contains(w.as_str()))
            })
            .filter(|d| {
                let runs = commands::agent_use(d.id) == AgentUse::Runs;
                hidden += usize::from(!runs && !include_interactive);
                runs || include_interactive
            })
            .map(|d| {
                let usage = commands::agent_use(d.id);
                let target = commands::agent_target(d.id);
                let mut entry = json!({
                    "key": d.key,
                    "label": d.label.trim_end_matches('…'),
                });
                if target != commands::AgentTarget::Nothing {
                    entry["acts_on"] = json!(target.label());
                }
                match (usage, commands::availability(d.id, context)) {
                    (AgentUse::Runs, Ok(())) => entry["available_now"] = json!(true),
                    (AgentUse::Runs, Err(why)) => {
                        entry["available_now"] = json!(false);
                        entry["why_not"] = json!(why.message());
                    }
                    (other, _) => {
                        entry["agent_can_run"] = json!(false);
                        entry["because"] = json!(usage_text(other));
                        entry["instead"] = json!(commands::agent_instead(d.id));
                        if let Some(why) = commands::agent_reason(d.id) {
                            entry["why_not"] = json!(why);
                        }
                    }
                }
                entry
            })
            .collect();
        json!({
            "commands": commands,
            "left_out": hidden,
            "note": if hidden > 0 {
                "Commands that need the mouse, a window or a file dialog are left out; include_interactive lists them"
            } else {
                ""
            },
        })
    }

    /// Select what an agent named, as clicks would. Returns the selection.
    fn agent_select(&mut self, args: &Value) -> Result<Value, String> {
        apply_agent_select(&self.project.template, &mut self.authoring, args)?;
        Ok(self.selection_json())
    }

    /// Whether what a command acts on is selected.
    fn agent_has(&self, target: commands::AgentTarget) -> bool {
        use commands::AgentTarget as T;
        let outline = |e: &BoundaryRef, line: bool| {
            self.project
                .template
                .panels
                .iter()
                .find(|p| p.id == e.panel)
                .and_then(|p| p.polygon.as_ref())
                .zip(e.edge.as_ref())
                .is_some_and(|(q, name)| {
                    if line {
                        q.lines.iter().any(|l| &l.id == name)
                    } else {
                        q.edges.contains(name)
                    }
                })
        };
        match target {
            T::Nothing => true,
            T::Pieces => !self.selected_panels().is_empty(),
            T::Segment => self
                .authoring
                .edge
                .as_ref()
                .is_some_and(|e| outline(e, false)),
            T::Line => self
                .authoring
                .edge
                .as_ref()
                .is_some_and(|e| outline(e, true)),
            T::Points => {
                self.authoring.anchor.is_some()
                    || self
                        .authoring
                        .board
                        .point_selections()
                        .values()
                        .any(|v| !v.is_empty())
            }
            T::Seam => self.authoring.selection.seam.is_some(),
            T::Mesh => false,
        }
    }

    fn agent_command(&mut self, ctx: &egui::Context, args: &Value) -> Result<ToolResult, String> {
        let key = args
            .get("key")
            .and_then(Value::as_str)
            .ok_or("command_run needs a key")?;
        let descriptor = commands::REGISTRY
            .iter()
            .find(|d| d.key == key)
            .ok_or_else(|| format!("No command '{key}': see command_list"))?;
        let usage = commands::agent_use(descriptor.id);
        if usage != commands::AgentUse::Runs {
            let label = descriptor.label.trim_end_matches('…');
            return Err(match commands::agent_instead(descriptor.id) {
                Some(tool) => format!(
                    "'{key}' ({label}) {}, so an agent cannot use it. Use {tool} instead.",
                    usage_text(usage)
                ),
                None => format!(
                    "'{key}' ({label}) {}, so an agent cannot use it ({}). Tell the person to \
                     choose it from the menu themselves.",
                    usage_text(usage),
                    commands::agent_reason(descriptor.id).unwrap_or("no agent tool does it yet")
                ),
            });
        }
        if let Some(target) = args.get("target") {
            self.agent_select(target)?;
        }
        let target = commands::agent_target(descriptor.id);
        if !self.agent_has(target) {
            return Err(format!(
                "'{key}' acts on {}: select it first (the select tool, or command_run's target)",
                target.label()
            ));
        }
        let before = self.authoring.history.done().count();
        let clear_before = self.blocker().is_none();
        if descriptor.id == commands::CommandId::ResetSimulation {
            match super::agent_base_tools::preflight_reset_project(
                &self.project,
                self.settings.contact.radius,
            ) {
                Ok((reset_project, scene)) => {
                    self.install_compiled_project(reset_project, scene);
                    return Ok(ToolResult::text(format!(
                        "Ran {key} ({}). {}",
                        descriptor.label.trim_end_matches('…'),
                        self.status,
                    )));
                }
                Err(problem) => {
                    return Err(format!(
                        "Resetting all layers at once would make multi-layer pieces overlap in \
                         their flat starting spots ({problem}), so the existing drape and undo \
                         history were kept untouched. Adjust or place only the piece you are \
                         working on (place_piece, set_sleeve, transform_piece) instead of \
                         resetting every layer"
                    ));
                }
            }
        }
        let sigs_before = self.snapshot_panel_signatures();
        self.dispatch_command(descriptor.id, ctx)?;
        let undoable = self.authoring.history.done().count() > before;
        let touched = self.changed_panels_since(&sigs_before);
        let mut note: Option<String> = None;
        match descriptor.id {
            commands::CommandId::Undo | commands::CommandId::Redo => {
                if clear_before && self.blocker().is_some() {
                    self.separate_ogc_for_panels(&touched);
                }
                if clear_before && let Some(problem) = self.blocker() {
                    note = Some(format!(
                        " Note: an initial overlap remains ({problem}); undo once more, move \
                         that piece clear, or run simulation.reset before simulating."
                    ));
                }
            }
            _ => self.guard_change_for(clear_before, undoable, &touched)?,
        }
        Ok(ToolResult::text(format!(
            "Ran {key} ({}). {}{}{}",
            descriptor.label.trim_end_matches('…'),
            self.status,
            if undoable { " (undoable)" } else { "" },
            note.unwrap_or_default()
        )))
    }

    /// Apply an editing tool's change through the history.
    fn agent_plan(&mut self, tool: &str, args: &Value) -> Result<ToolResult, String> {
        let mut edited_panels: Vec<String> = Vec::new();
        if let Some(p) = args.get("piece").and_then(Value::as_str)
            && let Ok(found) = agent_ops::find_piece(&self.project.template, p)
        {
            edited_panels.push(found.id.clone());
        }
        if let Some(list) = args.get("pieces").and_then(Value::as_array) {
            for item in list {
                if let Some(p) = item.as_str()
                    && let Ok(found) = agent_ops::find_piece(&self.project.template, p)
                    && !edited_panels.contains(&found.id)
                {
                    edited_panels.push(found.id.clone());
                }
            }
        }
        let plan = agent_ops::plan(&self.project.template, tool, args)?;
        let name = plan.history_name.unwrap_or_else(|| plan.command.name());
        let clear_before = self.blocker().is_none();
        if !self.edit_named(plan.command, name) {
            let mut error = self.status.clone();
            if tool == "move_points" && error.contains("unequal lengths") {
                error.push_str(
                    ". The segment is sewn to another piece: move the same points of both in \
                     one call, with pieces [this piece, the other] instead of piece",
                );
            }
            return Err(error);
        }
        self.guard_change_for(clear_before, true, &edited_panels)?;
        Ok(ToolResult::text(plan.done))
    }

    fn agent_open_attachment(
        &mut self,
        ctx: &egui::Context,
        args: &Value,
    ) -> Result<ToolResult, String> {
        let name = args.get("name").and_then(Value::as_str).unwrap_or("");
        let attachment = self
            .assistant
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
                format!("No attached file '{name}'. Attached: {}", names.join(", "))
            })?;
        let path = attachment.path.clone().ok_or(
            "This file was pasted, not opened from disk: ask the person to attach the file itself",
        )?;
        let importer = self.open_importer_with(ctx, &path)?;
        Ok(ToolResult::text(format!(
            "Opened {importer} with {name}. The person now checks it (scale, pieces) and presses \
             its import button; nothing changes until they do, and it can be undone. Tell them \
             so, and continue once they have imported it."
        )))
    }

    fn agent_place_piece(&mut self, args: &Value) -> Result<ToolResult, String> {
        let piece = agent_ops::find_piece(
            &self.project.template,
            args.get("piece").and_then(Value::as_str).unwrap_or(""),
        )?
        .id
        .clone();
        let anchor = args
            .get("anchor")
            .and_then(Value::as_str)
            .ok_or("Name an arrangement point (scene_summary lists them)")?;
        let clearance = args
            .get("clearance_cm")
            .and_then(Value::as_f64)
            .map(|c| c / 100.);
        let wrap = args.get("wrap").and_then(Value::as_bool);
        let clear_before = self.blocker().is_none();
        let before = self.authoring.history.done().count();
        let done = self.agent_place(&piece, anchor, clearance, wrap)?;
        let undoable = self.authoring.history.done().count() > before;
        self.guard_change_for(clear_before, undoable, std::slice::from_ref(&piece))?;
        Ok(ToolResult::text(done))
    }

    fn agent_avatar(&mut self, args: &Value) -> Result<ToolResult, String> {
        if self.pending {
            return Err("Wait for the current simulation step to finish, then try again".into());
        }
        if let Some(id) = args.get("preset").and_then(Value::as_str) {
            let preset = fashioncraft::avatar_look::PRESETS
                .iter()
                .find(|p| fashioncraft::agent::avatar_preset_id(p.name) == id)
                .ok_or_else(|| {
                    format!(
                        "No avatar preset '{id}'. They are: {}",
                        fashioncraft::agent::avatar_preset_ids().join(", ")
                    )
                })?;
            let obj = super::avatar_library_ui::write_made_avatar(
                &self.output,
                &(preset.body)(),
                &preset.look,
            )?;
            self.install_avatar_file(&obj)?;
            return Ok(ToolResult::text(format!(
                "The avatar is now '{}' from the library. The drape was reset: simulate again \
                 (pieces drafted for the old body may need draft_garment again).",
                preset.name
            )));
        }
        let overrides: BTreeMap<String, f64> = args
            .get("measurements_cm")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                    .collect()
            })
            .unwrap_or_default();
        if overrides.is_empty() {
            return Err("Give a library preset or measurements_cm".into());
        }
        self.agent_reshape_avatar(&overrides).map(ToolResult::text)
    }

    fn agent_grading(&mut self, args: &Value) -> Result<ToolResult, String> {
        use super::grading_ui::{Change, edit};
        use fashioncraft::garment::grading::Target;
        let text = |key: &str| -> Result<String, String> {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("'{key}' is missing"))
        };
        let group = self
            .project
            .template
            .grading
            .as_ref()
            .and_then(|g| g.groups.first())
            .cloned();
        let size_id = |name: &str| -> Result<String, String> {
            let g = group
                .as_ref()
                .ok_or("The garment has no sizes yet: create them first")?;
            g.sizes
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name) || s.id == name)
                .map(|s| s.id.clone())
                .ok_or_else(|| {
                    let names: Vec<&str> = g.sizes.iter().map(|s| s.name.as_str()).collect();
                    format!("No size '{name}'. The sizes are: {}", names.join(", "))
                })
        };
        let change = match args.get("action").and_then(Value::as_str).unwrap_or("") {
            "create" => {
                if group.is_some() {
                    return Err("The garment already has sizes: add_size adds more".into());
                }
                let sizes: Vec<String> = args
                    .get("sizes")
                    .and_then(Value::as_array)
                    .map(|v| {
                        v.iter()
                            .filter_map(|s| Some(s.as_str()?.to_owned()))
                            .collect()
                    })
                    .unwrap_or_default();
                let base = text("base")?;
                let at = sizes
                    .iter()
                    .position(|s| s.eq_ignore_ascii_case(&base))
                    .ok_or("The base must be one of the sizes")?;
                Change::Create(sizes, at)
            }
            "add_size" => {
                let g = group.as_ref().ok_or("Create sizes first")?.id.clone();
                let name = text("size")?;
                let after = match args.get("after").and_then(Value::as_str) {
                    Some(a) => Some(size_id(a)?),
                    None => None,
                };
                edit("Add size", move |grading, _| {
                    grading.add_size(&g, &name, after.as_deref()).map(|_| ())
                })
            }
            "set_step" => {
                let panel = agent_ops::find_piece(&self.project.template, &text("piece")?)?
                    .id
                    .clone();
                let segment = text("segment")?;
                let step = glam::DVec2::new(
                    args.get("dx_mm").and_then(Value::as_f64).unwrap_or(0.),
                    args.get("dy_mm").and_then(Value::as_f64).unwrap_or(0.),
                ) / 1000.;
                let target = Target::Point {
                    panel,
                    edge: segment,
                };
                edit("Grade rule", move |grading, _| {
                    grading.set_step(&target, step)
                })
            }
            "show" => {
                let g = group.as_ref().ok_or("Create sizes first")?.id.clone();
                Change::Show(g, size_id(&text("size")?)?)
            }
            other => {
                return Err(format!(
                    "action '{other}': create, add_size, set_step or show"
                ));
            }
        };
        let before = serde_json::to_string(&self.project.template.grading).unwrap_or_default();
        self.apply_grading_change(change);
        if serde_json::to_string(&self.project.template.grading).unwrap_or_default() == before {
            return Err(format!("Nothing changed: {}", self.status));
        }
        Ok(ToolResult::json(&json!({
            "done": self.status,
            "sizes": agent_ops::describe_grading(&self.project.template),
        })))
    }

    fn agent_render(&mut self, args: &Value) -> Result<Pending, String> {
        let name = fashioncraft::agent::plain_name(
            args.get("name").and_then(Value::as_str).unwrap_or(""),
        )?;
        let seconds = args
            .get("seconds")
            .and_then(Value::as_f64)
            .unwrap_or(20.)
            .clamp(3., 120.);
        if self.authoring.selection.garment_rect.is_none() {
            return Err(
                "The 3D view is not on screen: show it (Window › 3D only or Split view)".into(),
            );
        }
        let dir = fashioncraft::agent::documents_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let was_open = self.authoring.render.open;
        if !was_open {
            self.open_photoreal_render();
        }
        let started = Instant::now();
        Ok(Pending::Render {
            started,
            until: started + Duration::from_secs_f64(seconds),
            path: dir.join(format!("{}.png", name.trim_end_matches(".png"))),
            saved: None,
            was_open,
        })
    }

    /// The pieces an agent named, or every piece; unknown ids are an error.
    fn named_pieces(&self, args: &Value) -> Result<Vec<String>, String> {
        let panels = &self.project.template.panels;
        match args.get("pieces").and_then(Value::as_array) {
            None => Ok(panels.iter().map(|p| p.id.clone()).collect()),
            Some(ids) => ids
                .iter()
                .map(|id| {
                    agent_ops::find_piece(&self.project.template, id.as_str().unwrap_or(""))
                        .map(|p| p.id.clone())
                })
                .collect(),
        }
    }

    fn agent_fabric(&mut self, args: &Value) -> Result<ToolResult, String> {
        let id = args.get("preset").and_then(Value::as_str).unwrap_or("");
        let preset = fashioncraft::fabrics::PRESETS
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("no fabric preset '{id}'"))?;
        let pieces = self.named_pieces(args)?;
        let every = args.get("pieces").is_none();
        let name = format!("{} (approx.)", preset.name);
        for (k, panel) in pieces.iter().enumerate() {
            if every && k > 0 {
                break;
            }
            if !self.edit(Command::Fabric {
                panel: panel.clone(),
                name: name.clone(),
                properties: preset.properties(),
                all_panels: every,
                provenance: Some(fashioncraft::garment::template::FabricProvenance::preset(
                    preset.id,
                )),
            }) {
                return Err(self.status.clone());
            }
        }
        Ok(ToolResult::text(format!(
            "{} on {} piece(s). Indicative values: calibrate on the real fabric.",
            preset.name,
            pieces.len()
        )))
    }

    fn agent_color(&mut self, args: &Value) -> Result<ToolResult, String> {
        let rgb: Vec<u8> = args
            .get("rgb")
            .and_then(Value::as_array)
            .map(|v| {
                v.iter()
                    .filter_map(|c| c.as_u64().map(|c| c.min(255) as u8))
                    .collect()
            })
            .unwrap_or_default();
        let [r, g, b] = rgb[..] else {
            return Err("rgb needs three numbers from 0 to 255".into());
        };
        let pieces = self.named_pieces(args)?;
        let mut fabrics: Vec<String> = self
            .project
            .template
            .panels
            .iter()
            .filter(|p| pieces.contains(&p.id))
            .map(|p| p.fabric.clone())
            .collect();
        fabrics.sort();
        fabrics.dedup();
        for fabric in &fabrics {
            let mut appearance = self
                .project
                .template
                .fabric_appearance
                .get(fabric)
                .cloned()
                .unwrap_or_default();
            appearance.color_srgb = [r, g, b];
            if !self.edit(Command::FabricAppearance {
                fabric: fabric.clone(),
                appearance: Some(appearance),
            }) {
                return Err(self.status.clone());
            }
        }
        Ok(ToolResult::text(format!(
            "Coloured {} fabric(s) rgb({r}, {g}, {b}); every piece of the same fabric changes too.",
            fabrics.len()
        )))
    }

    /// Saves a copy: the open project keeps its own file (the person's Save goes there), its
    /// recovery snapshot and its unsaved mark, and a file already there is replaced only when
    /// asked.
    fn agent_save(&mut self, ctx: &egui::Context, args: &Value) -> Result<ToolResult, String> {
        let dir = fashioncraft::agent::documents_dir();
        let path = fashioncraft::agent::project_copy_path(
            &dir,
            args.get("name").and_then(Value::as_str).unwrap_or(""),
            args.get("overwrite").and_then(Value::as_bool) == Some(true),
        )?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let saved = self.save_document_copy(ctx, path)?;
        let open = match &self.document.path {
            Some(own) => format!("the open project is still saved to {}", own.display()),
            None => "the open project still has no file of its own".to_owned(),
        };
        Ok(ToolResult::text(format!(
            "Saved a copy at {saved}; {open} when the person saves it."
        )))
    }

    fn agent_export(&mut self, ctx: &egui::Context, args: &Value) -> Result<ToolResult, String> {
        let name = fashioncraft::agent::plain_name(
            args.get("name").and_then(Value::as_str).unwrap_or(""),
        )?;
        let dir = fashioncraft::agent::documents_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = match args.get("format").and_then(Value::as_str) {
            Some("obj") => {
                let stem = fashioncraft::agent::strip_case_insensitive_suffix(&name, ".obj");
                let path = dir.join(format!("{stem}.obj"));
                self.export_obj_to(ctx, &path)?;
                path
            }
            Some("glb") => {
                let stem = fashioncraft::agent::strip_case_insensitive_suffix(&name, ".glb");
                let path = dir.join(format!("{stem}.glb"));
                self.export_gltf_to(&path)?;
                path
            }
            other => return Err(format!("unknown format {other:?}: obj or glb")),
        };
        Ok(ToolResult::text(format!("Exported {}", path.display())))
    }
}

fn usage_text(usage: commands::AgentUse) -> &'static str {
    use commands::AgentUse as U;
    match usage {
        U::Runs => "runs",
        U::Mouse => "waits for clicks or drags with the mouse",
        U::Window => "opens a window for a person to fill in",
        U::Dialog => "opens a file dialog",
        U::Web => "opens a web page",
    }
}

/// A picture for the model, at most 1280 pixels a side (about what a model sees; a smaller one
/// uploads faster), as PNG with a line saying what it shows.
fn picture_result(mut picture: image::RgbaImage, whole_window: bool) -> Result<ToolResult, String> {
    let longest = picture.width().max(picture.height());
    if longest > 1280 {
        let scale = 1280. / longest as f32;
        picture = image::imageops::resize(
            &picture,
            (picture.width() as f32 * scale) as u32,
            (picture.height() as f32 * scale) as u32,
            image::imageops::FilterType::Triangle,
        );
    }
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(picture)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(ToolResult {
        content: vec![
            Content::Image {
                data: fashioncraft::agent::base64(&png),
                mime_type: "image/png".into(),
            },
            Content::Text {
                text: if whole_window {
                    "The whole window now."
                } else {
                    "The 3D view now."
                }
                .into(),
            },
        ],
        is_error: false,
    })
}

pub(super) fn apply_agent_select(
    template: &fashioncraft::garment::GarmentTemplate,
    authoring: &mut AuthoringUi,
    args: &Value,
) -> Result<(), String> {
    let clear_specific = |a: &mut AuthoringUi| {
        a.selection.seam = None;
        a.selection.seam_card = None;
        a.selection.board_menu = None;
        a.edge = None;
        a.anchor = None;
        a.board.selection.clear();
        a.board.selection_panel = None;
        a.board.point_groups.clear();
    };
    if args.get("clear").and_then(Value::as_bool) == Some(true) {
        authoring.selected = None;
        authoring.selection.panels.clear();
        clear_specific(authoring);
    }
    if let Some(ids) = args.get("pieces").and_then(Value::as_array) {
        let ids: Vec<String> = ids
            .iter()
            .map(|v| {
                agent_ops::find_piece(template, v.as_str().unwrap_or("")).map(|p| p.id.clone())
            })
            .collect::<Result<_, _>>()?;
        clear_specific(authoring);
        authoring.selection.panels = ids.iter().cloned().collect();
        authoring.selected = ids.first().cloned();
    }
    if let Some(key) = args.get("piece").and_then(Value::as_str) {
        let panel = agent_ops::find_piece(template, key)?;
        let id = panel.id.clone();
        let next_edge = if let Some(segment) = args.get("segment").and_then(Value::as_str) {
            let polygon = panel.polygon.as_ref();
            let known = polygon.is_some_and(|q| {
                q.edges.iter().any(|e| e == segment) || q.lines.iter().any(|l| l.id == segment)
            });
            if !known {
                return Err(format!(
                    "Piece {id} has no segment or internal line '{segment}': see piece_detail"
                ));
            }
            Some(BoundaryRef {
                reversed: false,
                panel: id.clone(),
                side: Side::Top,
                edge: Some(segment.to_owned()),
                range: [0., 1.],
            })
        } else {
            None
        };
        let next_point = if let Some(k) = args.get("point").and_then(Value::as_u64) {
            let k = k as usize;
            let n = panel.polygon.as_ref().map_or(0, |q| q.points.len());
            if k >= n {
                return Err(format!(
                    "Piece {id} has points 0 to {}",
                    n.saturating_sub(1)
                ));
            }
            Some(k)
        } else {
            None
        };
        clear_specific(authoring);
        authoring.edge = next_edge;
        if let Some(k) = next_point {
            authoring.anchor = Some((id.clone(), k));
            authoring.board.selection_panel = Some(id.clone());
            authoring.board.selection = vec![k];
        }
        authoring.selected = Some(id.clone());
        authoring.selection.panels = [id].into_iter().collect();
    }
    if let Some(seam) = args.get("seam").and_then(Value::as_str) {
        let spec = template
            .seams
            .iter()
            .find(|s| s.id == seam)
            .ok_or_else(|| format!("No seam '{seam}': see scene_summary"))?;
        authoring.edge = Some(spec.a.clone());
        authoring.selection.seam = Some(seam.to_owned());
        authoring.selection.seam_card = None;
        authoring.selection.board_menu = None;
    }
    Ok(())
}
