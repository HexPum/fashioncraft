//! Agent tools without a window: `fashioncraft-cli mcp --headless` and the photo bench run
//! FashionCraft's MCP tools against a [`HeadlessSession`], a project, its compiled scene and
//! its undo history held in memory, on the CPU.
//!
//! The session reuses the modules the window's tools use (`agent_ops`, `agent_check`,
//! `agent_build`, `agent_edit`, `agent_base`, `garment_spec`, `body_comfort`, `authoring`), so
//! a tool's answer has the same shape as in the window. What differs, and says so in its
//! answers:
//!
//! - **Simulation** is CPU VBD with OGC contact, stepped in the calling thread. `simulate`'s
//!   `seconds` are *simulated* seconds here (the window's are wall-clock seconds), and a
//!   wall-clock cap ([`HeadlessOptions::wall_seconds_cap`]) stops a run that would take too
//!   long. A start with seams open wider than 5 cm uses the window's transient implicit seam
//!   stiffness ramp (0.25 → 0.60 → 1.00 of each seam's compiled stiffness) and the rest check
//!   waits for the full stiffness; the compiled garment kept in the scene always has 1.0.
//! - **Pictures** (`screenshot`, `check_garment` with `view`, `camera` with `screenshot`) come
//!   from a small software rasterizer ([`raster`]): orthographic, flat-shaded, no textures.
//!   The path-traced `render` and `render_settings` need the window's GPU and are refused.
//! - **Commands** (`command_list`, `command_run`) are the few that make sense without a
//!   window: undo, redo, resetting the drape and turning the view.
//! - Tools that need the mouse, a window or the GPU (`render`, `render_settings`, `grab`,
//!   `style_line`, `trace_on_body`, `place_graphic`, `attach_prop_3d`) answer with an error
//!   that says so.
//!
//! Nothing here depends on egui, eframe or wgpu.
use crate::agent::{self, AppLink, Content, ToolResult};
use crate::agent_build::{self, Build, Lay};
use crate::agent_ops::{self, Live};
use crate::authoring::{self, Command, Edit, History};
use crate::fitting::{AvatarPose, FittingProject, FittingScene};
use crate::garment::GarmentTemplate;
use crate::garment::presets::{self, GarmentKind};
use crate::garment::template::FabricProvenance;
use crate::vbd::{VbdSettings, VbdSolver};
use crate::{agent_base, agent_check, agent_edit, garment_spec};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub mod raster;

/// The bundled mannequin, relative to the assets folder.
pub const MANNEQUIN: &str = "makehuman/mannequin.obj";

/// The folder holding the bundled assets: `FASHIONCRAFT_ASSETS`, then an installed copy beside
/// the program, then the source tree it was built from.
pub fn assets_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FASHIONCRAFT_ASSETS") {
        return Some(dir.into());
    }
    let beside = std::env::current_exe().ok().and_then(|exe| {
        let exe = exe.canonicalize().unwrap_or(exe);
        let dir = exe.parent()?.to_path_buf();
        [
            dir.join("../Resources/assets"),
            dir.join("assets"),
            dir.join("../share/fashioncraft/assets"),
        ]
        .into_iter()
        .find(|d| d.join(MANNEQUIN).is_file())
    });
    beside.or_else(|| {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
        dev.join(MANNEQUIN).is_file().then_some(dev)
    })
}

/// The mannequin's OBJ, where [`assets_dir`] finds it.
pub fn default_avatar_path() -> PathBuf {
    assets_dir()
        .unwrap_or_else(|| PathBuf::from("assets"))
        .join(MANNEQUIN)
}

/// How a headless session saves, simulates and finds attached pictures.
#[derive(Clone, Debug)]
pub struct HeadlessOptions {
    /// Where `save_project` and `export_garment` write (Documents/FashionCraft by default).
    pub documents_dir: PathBuf,
    /// Where avatars made by `set_avatar` and `avatar_maker` are written.
    pub work_dir: PathBuf,
    /// Pictures the person attached, for `open_attachment`.
    pub attachments: Vec<PathBuf>,
    /// Most simulated seconds a `simulate` (or `garment_spec`'s drape) runs when it does not
    /// say, and at most what it may ask for.
    pub sim_seconds_cap: f64,
    /// Most wall-clock seconds one simulation runs, whatever was asked.
    pub wall_seconds_cap: f64,
    /// Simulated seconds before the rest check may stop a drape (it starts still, then falls).
    pub settle_min_seconds: f64,
    /// Width and height of pictures, pixels.
    pub picture_size: [u32; 2],
}

impl Default for HeadlessOptions {
    fn default() -> Self {
        Self {
            documents_dir: agent::documents_dir(),
            work_dir: std::env::temp_dir()
                .join(format!("fashioncraft-headless-{}", std::process::id())),
            attachments: Vec::new(),
            sim_seconds_cap: 10.,
            wall_seconds_cap: 600.,
            settle_min_seconds: 1.,
            picture_size: [640, 960],
        }
    }
}

/// What is selected, as the window's selection tools would leave it.
#[derive(Clone, Debug, Default)]
struct Selection {
    pieces: Vec<String>,
    segment: Option<(String, String)>,
    point: Option<(String, usize)>,
    seam: Option<String>,
}

/// The editor's default solver settings ("Normal" quality, cotton-on-skin friction).
pub fn editor_settings() -> VbdSettings {
    VbdSettings {
        dt: 1. / 60.,
        iterations: 16,
        friction: crate::vbd::EDITOR_FRICTION,
        ..Default::default()
    }
}

/// The window's simulation quality presets: name, time step, iterations.
pub const QUALITY_PRESETS: [(&str, f64, usize); 3] = [
    ("Fast", 1. / 60., 8),
    ("Normal", 1. / 60., 16),
    ("Accurate", 1. / 120., 32),
];

/// The commands `command_run` runs without a window: key, label, what it does.
pub const COMMANDS: &[(&str, &str)] = &[
    ("edit.undo", "Undo"),
    ("edit.redo", "Redo"),
    ("simulation.reset", "Reset simulation"),
    ("view.front", "Front view"),
    ("view.back", "Back view"),
    ("view.avatar_left", "Avatar's left side"),
    ("view.avatar_right", "Avatar's right side"),
    ("view.three_quarter_left", "Three-quarter left view"),
    ("view.three_quarter_right", "Three-quarter right view"),
    ("view.top", "Top view"),
    ("view.bottom", "Bottom view"),
];

/// Tools that need the window (its GPU, its mouse, its dialogs): refused with this reason.
const WINDOW_ONLY: &[(&str, &str)] = &[
    (
        "render",
        "the photoreal render is path-traced on the window's GPU; a headless session has none. \
         Use screenshot for a software-rendered picture",
    ),
    (
        "render_settings",
        "render settings belong to the window's GPU renderer",
    ),
    (
        "grab",
        "pulling cloth runs on the window's live simulation; use pin, transform_piece or \
         move_points instead",
    ),
    (
        "style_line",
        "style lines are picked on the window's 3D view; edit the pattern with move_points, \
         bend_segment or add_internal_line instead",
    ),
    (
        "trace_on_body",
        "tracing on the body needs the window's 3D view",
    ),
    (
        "place_graphic",
        "graphics are placed and previewed in the window",
    ),
    (
        "attach_prop_3d",
        "props are imported and previewed in the window",
    ),
];

/// A FashionCraft project worked on without a window, answering the agent tools.
pub struct HeadlessSession {
    pub project: FittingProject,
    pub scene: FittingScene,
    pub history: History,
    pub settings: VbdSettings,
    pub options: HeadlessOptions,
    /// The project file it was opened from, if any.
    pub path: Option<PathBuf>,
    /// Why the last simulation stopped on an error, if it did.
    pub simulation_error: Option<String>,
    /// Whether the project changed since it was opened.
    pub dirty: bool,
    /// What the last change did, as the window's status line says it.
    pub status: String,
    selection: Selection,
    /// The picture's view: yaw and pitch, degrees.
    view: (f64, f64),
    /// The last scene_summary, for answering the next one with what changed.
    last_summary: Option<Value>,
    /// The last simulation's figures (simulated and wall-clock seconds, ramp stages).
    last_run: Option<Value>,
}

fn cm(m: f64) -> f64 {
    agent_ops::cm(m)
}

fn centimetres(v: f64) -> f64 {
    (v * 1000.).round() / 10.
}

fn number(args: &Value, key: &str) -> Option<f64> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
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

/// The avatar's surface and joints, from its OBJ and the sidecar next to it.
struct Measured {
    body: crate::avatar::SurfaceMesh,
    joints: BTreeMap<String, DVec3>,
    now: crate::avatar_shape::BodyMeasurements,
}

fn measure(path: &Path) -> Result<Measured, String> {
    let body = crate::avatar::SurfaceMesh::load_obj(path)?;
    let sidecar = crate::garment::arrangement::load_sidecar(path)?
        .ok_or("This avatar's joints are unknown and cannot be estimated from its shape")?;
    let joints: BTreeMap<String, DVec3> = sidecar
        .landmarks
        .into_iter()
        .map(|l| (l.id, l.position_m))
        .collect();
    let now = crate::avatar_shape::measure(&body, &joints)?;
    Ok(Measured { body, joints, now })
}

/// The avatar's own measurements by name, as the window's avatar editor lists them.
const BODY_FIELDS: [&str; 6] = ["height", "bust", "waist", "hip", "arm", "inseam"];
const SHIRT_FIELDS: [&str; 8] = [
    "bust", "hip", "ease", "length", "shoulder", "sleeve", "cuff", "top",
];
const DRESS_FIELDS: [&str; 8] = [
    "bust",
    "hip",
    "ease",
    "length",
    "shoulder",
    "hip_depth",
    "flare",
    "top",
];
const BLOUSE_FIELDS: [&str; 9] = [
    "bust",
    "hip",
    "ease",
    "length",
    "shoulder",
    "upper_arm",
    "sleeve",
    "cuff",
    "top",
];
const SKIRT_FIELDS: [&str; 7] = [
    "waist",
    "hip",
    "ease",
    "hip_depth",
    "length",
    "flare",
    "waist_height",
];
const TROUSERS_FIELDS: [&str; 8] = [
    "waist",
    "hip",
    "ease",
    "hip_depth",
    "rise",
    "length",
    "hem",
    "waist_height",
];

fn body_cm(m: &crate::avatar_shape::BodyMeasurements) -> [f64; 6] {
    [
        m.height_m, m.bust_m, m.waist_m, m.hip_m, m.arm_m, m.inseam_m,
    ]
    .map(|v| (v * 1000.).round() / 10.)
}

fn with_overrides<const N: usize>(
    mut values: [f64; N],
    names: &[&str; N],
    overrides: &BTreeMap<String, f64>,
) -> Result<[f64; N], String> {
    for (name, value) in overrides {
        let Some(i) = names.iter().position(|n| n == name) else {
            return Err(format!(
                "unknown measurement '{name}'; this garment takes {}",
                names.join(", ")
            ));
        };
        if !value.is_finite() || *value < 0. || *value > 400. {
            return Err(format!("{name} = {value} cm is out of range"));
        }
        values[i] = *value;
    }
    Ok(values)
}

fn listed<const N: usize>(names: &[&str; N], values: &[f64; N]) -> String {
    names
        .iter()
        .zip(values)
        .map(|(n, v)| format!("{n} {v:.1}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn cm_of<const N: usize>(values: [f64; N]) -> [f64; N] {
    values.map(|v| (v * 1000.).round() / 10.)
}

fn joint(measured: &Measured, id: &str) -> Result<DVec3, String> {
    measured
        .joints
        .get(id)
        .copied()
        .ok_or_else(|| format!("The avatar lacks the joint {id}"))
}

/// The solver's "faces A and B" with the piece (or the avatar) each belongs to.
pub fn name_faces_in(
    garment: &crate::garment::CompiledGarment,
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
            .filter(|t| t.vertices.iter().all(|v| *v < x.len()))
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

/// Whether every cloth point moves slower than the check's rest thresholds.
pub fn at_rest(v: &[DVec3]) -> bool {
    if v.is_empty() {
        return false;
    }
    let n = v.len() as f64;
    let rms = (v.iter().map(|x| x.length_squared()).sum::<f64>() / n).sqrt();
    let max = v.iter().map(|x| x.length()).fold(0., f64::max);
    rms < agent_check::SETTLED_RMS_SPEED && max < agent_check::SETTLED_MAX_SPEED
}

impl HeadlessSession {
    /// A session on `project`, compiled.
    pub fn new(project: FittingProject, options: HeadlessOptions) -> Result<Self, String> {
        let scene = project.compile()?;
        let settings = project.simulation.clone().unwrap_or_else(editor_settings);
        Ok(Self {
            project,
            scene,
            history: History::default(),
            settings,
            options,
            path: None,
            simulation_error: None,
            dirty: false,
            status: "Ready".into(),
            selection: Selection::default(),
            view: (0., 0.),
            last_summary: None,
            last_run: None,
        })
    }

    /// An empty project on `avatar`: the avatar and nothing else.
    pub fn empty(avatar: PathBuf, options: HeadlessOptions) -> Result<Self, String> {
        Self::new(FittingProject::empty(avatar), options)
    }

    /// The project saved at `path`.
    pub fn open(path: &Path, options: HeadlessOptions) -> Result<Self, String> {
        let (project, warnings) = FittingProject::load_with_warnings(path)?;
        let mut session = Self::new(project, options)?;
        session.path = Some(path.to_owned());
        for warning in &warnings {
            eprintln!("fashioncraft: {warning}");
        }
        if !warnings.is_empty() {
            session.status = warnings.join(" · ");
        }
        Ok(session)
    }

    /// The drape as it stands: seam gaps mean something once the cloth has left its layout.
    pub fn live(&self) -> Live<'_> {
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

    fn avatar_present(&self) -> bool {
        !self.project.avatar_removed && !self.scene.collider.surface.vertices.is_empty()
    }

    /// Whether the cloth can start simulating from where it is now: None, or why not.
    pub fn start_problem(&self) -> Option<String> {
        if self.scene.state.x.is_empty() {
            return None;
        }
        VbdSolver::new(
            self.scene.garment.clone(),
            Some(&self.scene.collider.surface),
            &self.scene.state,
        )
        .err()
        .map(|e| name_faces_in(&self.scene.garment, &self.scene.state.x, &e))
    }

    // --- Edits through the history -------------------------------------------------------

    /// Installs an edit as the window's editor does: the template, the compiled garment and a
    /// starting state that keeps each unchanged piece's drape when that starts clear.
    fn install(&mut self, edit: Edit) {
        if authoring::only_appearance_changed(&self.project.template, &edit.template) {
            self.project.template = edit.template;
            self.dirty = true;
            self.status = "Draft metadata updated".into();
            return;
        }
        self.simulation_error = None;
        self.dirty = true;
        if edit.reset_simulation {
            let flat = edit.state_after(&self.scene.garment, &self.scene.state);
            let kept = edit.state_keeping_drape(&self.scene.garment, &self.scene.state);
            self.scene.state = if kept.x == flat.x {
                flat
            } else {
                match crate::avatar::diagnostics::check_vbd_initialization(
                    Arc::new(edit.garment.clone()),
                    &self.scene.collider.surface,
                    &kept,
                ) {
                    Ok(()) => kept,
                    Err(_) => flat,
                }
            };
            self.scene.garment = Arc::new(edit.garment);
        }
        self.project.template = edit.template;
        self.project.state = None;
        self.project.mesh_signature = None;
        self.project.prearrange = false;
        let ids: Vec<String> = self
            .project
            .template
            .panels
            .iter()
            .map(|p| p.id.clone())
            .collect();
        self.selection.pieces.retain(|id| ids.contains(id));
        if self
            .selection
            .segment
            .as_ref()
            .is_some_and(|(p, _)| !ids.contains(p))
        {
            self.selection.segment = None;
        }
        if self
            .selection
            .point
            .as_ref()
            .is_some_and(|(p, _)| !ids.contains(p))
        {
            self.selection.point = None;
        }
        self.status = "Edited".into();
    }

    fn install_named(
        &mut self,
        applied: Result<Edit, String>,
        name: &str,
        names: &[(String, String)],
    ) -> Result<(), String> {
        let mut edit = applied.inspect_err(|e| self.status = e.clone())?;
        for (id, new_name) in names {
            if let Some(p) = edit.template.panels.iter_mut().find(|p| &p.id == id) {
                p.name = new_name.clone();
            }
        }
        if names.is_empty() {
            agent_build::name_new_pieces(&self.project.template, &mut edit.template);
        }
        let new: Vec<String> = edit
            .template
            .panels
            .iter()
            .filter(|p| !self.project.template.panels.iter().any(|o| o.id == p.id))
            .map(|p| p.id.clone())
            .collect();
        agent_build::spread_on_board(&mut edit.template, &new);
        if edit.reset_simulation
            && (!self.project.template.pin_targets.is_empty()
                || !self.project.template.frozen_panels.is_empty()
                || !edit.template.pin_targets.is_empty()
                || !edit.template.frozen_panels.is_empty())
        {
            let next = edit.state_after(&self.scene.garment, &self.scene.state);
            if let Err(e) = VbdSolver::new(
                Arc::new(edit.garment.clone()),
                Some(&self.scene.collider.surface),
                &next,
            ) {
                self.status = e.clone();
                return Err(e);
            }
        }
        self.history
            .record_named(self.project.template.clone(), name);
        self.install(edit);
        Ok(())
    }

    /// Applies one command through the history, named `name` there.
    pub fn edit_named(&mut self, command: Command, name: &str) -> Result<(), String> {
        let applied = authoring::apply(&self.project.template, command);
        self.install_named(applied, name, &[])
    }

    /// Applies one command through the history, named after the command.
    pub fn edit(&mut self, command: Command) -> Result<(), String> {
        let name = command.name();
        self.edit_named(command, name)
    }

    /// Several commands applied one after another, recorded as one undo step.
    pub fn edit_sequence(
        &mut self,
        commands: Vec<Command>,
        names: &[(String, String)],
        name: &str,
    ) -> Result<(), String> {
        let applied = agent_build::compose(&self.project.template, &commands);
        self.install_named(applied, name, names)
    }

    /// Undo (or redo) one edit; the restored template must start clear when pins hold cloth.
    pub fn undo(&mut self, redo: bool) -> Result<(), String> {
        let previous = self.scene.garment.clone();
        let state = self.scene.state.clone();
        let avatar = self.scene.collider.surface.clone();
        let had_holds = !self.project.template.pin_targets.is_empty()
            || !self.project.template.frozen_panels.is_empty();
        let edit = self
            .history
            .restore_checked(&self.project.template, redo, |edit| {
                if edit.reset_simulation
                    && (had_holds
                        || !edit.template.pin_targets.is_empty()
                        || !edit.template.frozen_panels.is_empty())
                {
                    VbdSolver::new(
                        Arc::new(edit.garment.clone()),
                        Some(&avatar),
                        &edit.state_after(&previous, &state),
                    )?;
                }
                Ok(())
            })?;
        self.install(edit);
        self.status = if redo { "Redone" } else { "Undone" }.into();
        Ok(())
    }

    /// Replaces the project (a garment drafted instead of the one there): one undo step.
    fn load(&mut self, project: FittingProject) -> Result<(), String> {
        let scene = project.compile()?;
        self.history
            .record_named(self.project.template.clone(), "Load");
        self.scene = scene;
        self.project = project;
        self.dirty = true;
        self.simulation_error = None;
        self.selection = Selection::default();
        self.status = "New arrangement · run to assemble the seams".into();
        Ok(())
    }

    /// Lays the hanging details (ruffles) again from what they hang from.
    fn relay_hanging_details(&mut self) -> bool {
        let lays = agent_build::hanging_details(&self.project.template);
        if lays.is_empty() {
            return false;
        }
        let collider = self
            .avatar_present()
            .then_some(self.scene.collider.as_ref());
        let base = self.settings.contact.radius * 2. + 0.002;
        let axis = self.body_axis();
        for clearance in [base, 2. * base, 4. * base] {
            let mut candidate = self.scene.state.clone();
            for lay in &lays {
                for (v, p) in agent_build::lay_with_collider(
                    &self.scene.garment,
                    &candidate.x,
                    lay,
                    clearance,
                    axis,
                    collider,
                ) {
                    if v < candidate.x.len() {
                        candidate.x[v] = p;
                        candidate.v[v] = DVec3::ZERO;
                    }
                }
            }
            if VbdSolver::new(
                self.scene.garment.clone(),
                Some(&self.scene.collider.surface),
                &candidate,
            )
            .is_ok()
            {
                self.scene.state = candidate;
                return true;
            }
        }
        false
    }

    /// Separates `edited` pieces (and their sewn bands) in 3D so the solver can start; never
    /// touches 2D rest geometry.
    fn separate_for_panels(&mut self, edited: &[String]) -> bool {
        use crate::garment::sdf_arrange::{self, ArrangeOptions};
        let collider = self
            .avatar_present()
            .then_some(self.scene.collider.as_ref());
        let mut candidate = self.scene.state.clone();
        let draped_edit = !edited.is_empty()
            && edited.iter().any(|id| {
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
            collider,
            edited,
            opts,
        ) {
            Ok(report) if report.cleared => {
                self.scene.state = candidate;
                true
            }
            _ => false,
        }
    }

    /// After a change: if cloth now starts inside cloth or the body where it did not before,
    /// try to clear it, and take the change back (when undoable) if that fails.
    fn guard_change_for(
        &mut self,
        clear_before: bool,
        undoable: bool,
        edited: &[String],
    ) -> Result<(), String> {
        if !clear_before {
            return Ok(());
        }
        if self.start_problem().is_some() {
            self.relay_hanging_details();
        }
        if self.start_problem().is_some() {
            self.separate_for_panels(edited);
        }
        let Some(problem) = self.start_problem() else {
            return Ok(());
        };
        if undoable {
            let _ = self.undo(false);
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

    fn panel_signatures(&self) -> BTreeMap<String, Vec<u8>> {
        let t = &self.project.template;
        t.panels
            .iter()
            .filter_map(|p| {
                let sig =
                    serde_json::to_vec(&(p, t.panel_wraps.get(&p.id), t.panel_layers.get(&p.id)))
                        .ok()?;
                Some((p.id.clone(), sig))
            })
            .collect()
    }

    fn changed_panels_since(&self, before: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
        let now = self.panel_signatures();
        now.iter()
            .filter(|(id, sig)| before.get(*id) != Some(sig))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// A point on the body's vertical axis (or the garment's middle without a body).
    fn body_axis(&self) -> DVec3 {
        let surface = &self.scene.collider.surface;
        if !self.avatar_present() {
            self.scene.state.x.iter().sum::<DVec3>() / self.scene.state.x.len().max(1) as f64
        } else {
            surface.vertices.iter().sum::<DVec3>() / surface.vertices.len() as f64
        }
    }

    /// Applies a built change through the history, then lays a new piece on the drape.
    fn apply_build(&mut self, build: Build) -> Result<ToolResult, String> {
        let before = build.lay.as_ref().map(|_| {
            (
                self.project.template.clone(),
                self.scene.garment.clone(),
                self.scene.state.clone(),
                build.commands.clone(),
            )
        });
        let clear_before = self.start_problem().is_none();
        let sigs = self.panel_signatures();
        self.edit_sequence(build.commands, &build.names, build.history_name)?;
        if let (Some(lay), Some(before)) = (&build.lay, before)
            && let Err(e) = self.lay_new_piece(lay, before)
        {
            let _ = self.undo(false);
            return Err(format!(
                "The new piece could not start on the garment ({e}), so nothing was changed. \
                 Add details before simulating (right after draft_garment), or reset the drape \
                 with command_run simulation.reset, add it, then simulate"
            ));
        }
        let mut touched = self.changed_panels_since(&sigs);
        if let Some(lay) = &build.lay {
            let piece = match lay {
                Lay::Up { piece, .. } | Lay::Down { piece, .. } | Lay::Over { piece, .. } => piece,
            };
            if !touched.contains(piece) {
                touched.push(piece.clone());
            }
        }
        if clear_before && self.start_problem().is_some() {
            self.relay_hanging_details();
        }
        if clear_before && self.start_problem().is_some() {
            self.separate_for_panels(&touched);
        }
        if clear_before && let Some(problem) = self.start_problem() {
            let _ = self.undo(false);
            return Err(format!(
                "That change would make cloth start inside other cloth or the body ({problem}), \
                 so it was undone. Place the piece clear instead (place_piece on an arrangement \
                 point; a sleeve with set_sleeve), or move it less"
            ));
        }
        Ok(ToolResult::text(build.done))
    }

    fn lay_new_piece(
        &mut self,
        lay: &Lay,
        (template, garment, state, commands): (
            GarmentTemplate,
            Arc<crate::garment::CompiledGarment>,
            crate::model::State,
            Vec<Command>,
        ),
    ) -> Result<(), String> {
        use crate::garment::sdf_arrange::{self, ArrangeOptions};
        let body = self.scene.collider.surface.clone();
        let collider = self
            .avatar_present()
            .then_some(self.scene.collider.as_ref());
        let (piece_id, host_id) = match lay {
            Lay::Over { piece, host, .. } => (piece.clone(), Some(host.clone())),
            Lay::Up { piece, .. } | Lay::Down { piece, .. } => (piece.clone(), None),
        };
        let mut start = agent_build::compose(&template, &commands)
            .map(|edit| edit.state_keeping_drape(&garment, &state))
            .ok()
            .filter(|s| s.x.len() == self.scene.state.x.len())
            .unwrap_or_else(|| self.scene.state.clone());
        if let (Some(host), Some(collider)) = (&host_id, collider) {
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
        let mut separate = vec![piece_id];
        separate.extend(host_id);
        let base = self.settings.contact.radius * 2. + 0.002;
        let mut last = String::new();
        for clearance in [base, 2. * base, 4. * base] {
            let placed = agent_build::lay_with_collider(
                &self.scene.garment,
                &start.x,
                lay,
                clearance,
                self.body_axis(),
                collider,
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
            let valid = VbdSolver::new(self.scene.garment.clone(), Some(&body), &candidate)
                .map(|_| ())
                .or_else(|_| {
                    let mut opts =
                        ArrangeOptions::from_contact_radius(self.settings.contact.radius);
                    opts.cloth_clearance_m = opts.cloth_clearance_m.max(clearance);
                    opts.max_wall_time = Some(Duration::from_millis(800));
                    sdf_arrange::separate_for_ogc(
                        &self.project.template,
                        &self.scene.garment,
                        &mut candidate,
                        collider,
                        &separate,
                        opts,
                    )
                    .map(|_| ())
                });
            match valid {
                Ok(()) => {
                    self.scene.state = candidate;
                    return Ok(());
                }
                Err(e) => last = e,
            }
        }
        Err(name_faces_in(
            &self.scene.garment,
            &self.scene.state.x,
            &last,
        ))
    }

    // --- Reading the scene ---------------------------------------------------------------

    fn avatar_body_cm(&self) -> Result<[f64; 6], String> {
        measure(&self.project.avatar_path).map(|m| body_cm(&m.now))
    }

    fn arrangement_sidecar(&self) -> Option<crate::garment::arrangement::Sidecar> {
        let sidecar = match self.project.avatar_pose.as_ref() {
            Some(posed) if !posed.pose.is_empty() => posed.posed_sidecar(&self.project.avatar_path),
            _ => crate::garment::arrangement::load_sidecar(&self.project.avatar_path),
        };
        sidecar.ok().flatten()
    }

    fn arrangement_anchor_ids(&self) -> Vec<String> {
        self.arrangement_sidecar()
            .map(|s| s.set.anchors.iter().map(|a| a.id.clone()).collect())
            .unwrap_or_default()
    }

    fn selection_json(&self) -> Value {
        let s = &self.selection;
        json!({
            "pieces": s.pieces,
            "segment": s.segment.as_ref().map(|(p, e)| format!("{p}.{e}")),
            "point": s.point.as_ref().map(|(p, k)| json!({"piece": p, "point": k})),
            "seam": s.seam,
        })
    }

    /// The scene in full, as the window's scene_summary gives it, with the comfort check once
    /// the garment is draped.
    pub fn scene_summary(&self) -> Value {
        let avatar = if self.project.avatar_removed {
            json!({"present": false})
        } else {
            let body = self.avatar_body_cm().map(|v| {
                BODY_FIELDS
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
                "arrangement_points": self.arrangement_anchor_ids().len(),
                "library_presets": agent::avatar_preset_ids().len(),
                "pose_presets": crate::avatar_rig::PRESETS.len(),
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
        let mut pieces = agent_ops::describe_pieces(template);
        for piece in &mut pieces {
            if let Some(range) = live
                .garment
                .panels
                .iter()
                .find(|p| piece["id"] == json!(p.id))
                .filter(|r| r.vertices.end <= x.len() && !r.vertices.is_empty())
            {
                let c = range.vertices.clone().map(|v| x[v]).sum::<DVec3>()
                    / range.vertices.len() as f64;
                piece["centre_3d_cm"] =
                    json!([centimetres(c.x), centimetres(c.y), centimetres(c.z)]);
            }
        }
        let comfort = live
            .simulated
            .then(|| self.comfort_report())
            .flatten()
            .map(|r| comfort_summary(&r));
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
            "comfort": comfort,
            "simulation_running": false,
            "unsaved_changes": self.dirty,
            "can_undo": self.history.can_undo(),
            "fabric_presets": crate::fabrics::PRESETS.len(),
            "units": "cm; 2D board coordinates: x right, y down",
            "headless": true,
        })
    }

    /// The 9-zone body comfort of the drape as it is, when there is an avatar.
    pub fn comfort_report(&self) -> Option<crate::body_comfort::ComfortReport> {
        if !self.avatar_present() || self.scene.state.x.is_empty() {
            return None;
        }
        let trims = crate::body_comfort::trim_sites(
            &self.project.template,
            &self.scene.garment,
            &self.scene.state.x,
        );
        crate::body_comfort::evaluate_static(
            &self.scene.garment,
            &self.scene.state.x,
            &self.scene.collider.surface,
            &self.settings.contact,
            &trims,
            true,
        )
        .ok()
    }

    /// When the simulation stopped on an error: the error with the pieces named, and what to
    /// do.
    pub fn simulation_problem(&self) -> Option<Value> {
        let error = self.simulation_error.as_ref()?;
        let starts_inside = error.contains("initial intersection")
            || (!error.contains("numerically unresolved") && error.contains("intersection"))
            || self.start_problem().is_some();
        let unresolved = !starts_inside && error.contains("numerically unresolved");
        Some(json!({
            "simulation_paused": true,
            "error": name_faces_in(&self.scene.garment, &self.scene.state.x, error),
            "what_to_do": if starts_inside {
                "Cloth starts inside other cloth or the body, so the simulation cannot run. Undo \
                 the change that caused it (command_run edit.undo), or move that piece clear \
                 (place_piece on an arrangement point; a sleeve with set_sleeve), or lay \
                 everything out again (command_run simulation.reset). Then simulate."
            } else if unresolved {
                "The draped cloth hit a tight pinch during simulation (its current state was \
                 kept unchanged and still starts clear). Widen, ease, or loosen the pinched area \
                 or seams before simulating again."
            } else {
                "Read the error, change what caused it, then simulate again."
            },
        }))
    }

    /// check_garment's full report: seams, strain, cloth inside the body, rest, and the 9-zone
    /// comfort once draped.
    pub fn garment_check(&self) -> Value {
        let body_cm = if self.project.avatar_removed {
            None
        } else {
            self.avatar_body_cm().ok()
        };
        let body = (!self.project.avatar_removed).then_some(self.scene.collider.as_ref());
        let live = self.live();
        let comfort = if live.simulated {
            self.comfort_report()
        } else {
            None
        };
        let mut report = agent_check::check_with_comfort(
            &agent_check::Input {
                template: &self.project.template,
                live,
                v: &self.scene.state.v,
                body,
                pressure: None,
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

    // --- Simulation ----------------------------------------------------------------------

    /// Simulates on the CPU for at most `seconds` simulated seconds (and the wall-clock cap),
    /// stopping once the cloth rests when `settle`. With seams open wider than 5 cm it ramps
    /// their stiffness 0.25 → 0.60 → 1.00 first; the rest check waits for 1.00, and the
    /// scene's compiled garment keeps 1.00 throughout. Returns the run's figures.
    pub fn run_simulation(&mut self, seconds: f64, settle: bool) -> Value {
        use crate::garment::sdf_arrange::{
            SEAM_RAMP_STAGES, open_seam_mask, scale_masked_garment_seams, seam_ramp_stage,
        };
        let started = Instant::now();
        self.simulation_error = None;
        let full = self.scene.garment.clone();
        if self.scene.state.x.is_empty() {
            return json!({"simulated_s": 0., "wall_s": 0., "stopped": "nothing to simulate"});
        }
        let base: Vec<f64> = full.seams.iter().map(|s| s.stiffness).collect();
        let mask = open_seam_mask(&full, &self.scene.state.x);
        let ramp = mask.iter().any(|&b| b);
        let final_stage = SEAM_RAMP_STAGES.len() - 1;
        let (mut stage, scale) = if ramp {
            seam_ramp_stage(0., seconds)
        } else {
            (final_stage, 1.)
        };
        let mut stages = vec![scale];
        let first = if ramp {
            Arc::new(scale_masked_garment_seams(&full, &base, &mask, scale))
        } else {
            full.clone()
        };
        let mut solver =
            match VbdSolver::new(first, Some(&self.scene.collider.surface), &self.scene.state) {
                Ok(s) => s,
                Err(e) => {
                    self.simulation_error = Some(e);
                    return json!({"simulated_s": 0., "wall_s": 0., "stopped": "did not start"});
                }
            };
        let start_time = self.scene.state.time;
        let wall_cap = Duration::from_secs_f64(self.options.wall_seconds_cap.max(0.1));
        let mut steps = 0usize;
        let mut stopped = "after the seconds given";
        let mut state = self.scene.state.clone();
        loop {
            let elapsed = state.time - start_time;
            if elapsed >= seconds - 1e-9 {
                break;
            }
            if started.elapsed() >= wall_cap {
                stopped = "at the wall-clock cap";
                break;
            }
            if let Err(e) = solver.step(&mut state, &self.settings, None) {
                self.simulation_error = Some(e);
                stopped = "on an error";
                break;
            }
            steps += 1;
            if stage < final_stage {
                // A hair over, so a stage due at the last step's time is not lost to rounding.
                let (next, scale) = seam_ramp_stage(state.time - start_time + 1e-9, seconds);
                if next > stage {
                    stage = next;
                    stages.push(scale);
                    let garment = if next >= final_stage {
                        full.clone()
                    } else {
                        Arc::new(scale_masked_garment_seams(&full, &base, &mask, scale))
                    };
                    if let Err(e) = solver.set_garment(garment) {
                        self.simulation_error = Some(e);
                        stopped = "on an error";
                        break;
                    }
                }
            }
            if settle
                && stage >= final_stage
                && state.time - start_time >= self.options.settle_min_seconds.min(seconds)
                && steps.is_multiple_of(10)
                && at_rest(&state.v)
            {
                stopped = "at rest";
                break;
            }
        }
        // `VbdSolver::step` commits a state only after a finite step, so after an error `state`
        // is the last good one and is kept. A run cut short mid-ramp still leaves the full
        // stiffness for the next one: the scene's garment was never scaled.
        self.scene.state = state;
        self.scene.garment = full;
        self.dirty = true;
        let run = json!({
            "simulated_s": ((self.scene.state.time - start_time) * 1000.).round() / 1000.,
            "wall_s": (started.elapsed().as_secs_f64() * 10.).round() / 10.,
            "steps": steps,
            "stopped": stopped,
            "seam_ramp": if ramp { json!(stages) } else { Value::Null },
            "seam_stiffness_at_end": 1.0,
            "backend": "CPU VBD + OGC",
        });
        self.last_run = Some(run.clone());
        run
    }

    /// simulate's answer: the run, the seams and the brief check.
    fn simulate_answer(&mut self, seconds: f64, settle: bool, built: Option<String>) -> ToolResult {
        let run = self.run_simulation(seconds, settle);
        let summary = self.scene_summary();
        let problem = self.simulation_problem();
        let seams = summary["seams"].as_array().cloned().unwrap_or_default();
        let open: Vec<Value> = seams
            .iter()
            .filter(|s| s["closed"] == json!(false) && s["active"] != json!(false))
            .map(|s| json!({"id": s["id"], "a": s["a"], "b": s["b"], "gap_mm": s["gap_mm"]}))
            .collect();
        let check = problem
            .is_none()
            .then(|| agent_check::brief(&self.garment_check()));
        let ok = check.as_ref().is_some_and(|c| c["ok"] == json!(true));
        let mut answer = json!({
            "simulated_seconds": run["simulated_s"],
            "wall_seconds": run["wall_s"],
            "stopped": run["stopped"],
            "seam_ramp": run["seam_ramp"],
            "problem": problem,
            "garment": summary["garment"],
            "seams": {"total": seams.len(), "closed": seams.len() - open.len(), "open": open},
            "warnings": summary["warnings"],
            "check": check,
            "comfort": summary["comfort"],
            "status": self.status,
            "next": if ok {
                "The check is ok: nothing to fix"
            } else {
                "Fix what check lists, then simulate again; check_garment with details true \
                 gives every number, with view a picture"
            },
            "note": "Headless: CPU simulation, seconds are simulated seconds",
        });
        if let Some(text) = built {
            answer["built"] = json!(text);
            answer["next"] = json!(if ok {
                "Built and checked. Take a screenshot to compare it with what was asked; correct \
                 only what differs, two or three changes at most"
            } else {
                "Built. Fix what check lists, or take a screenshot to compare it with what was \
                 asked; two or three corrections at most, then simulate"
            });
        }
        let mut result = ToolResult::json(&answer);
        result.is_error = problem.is_some();
        result
    }

    // --- Pictures ------------------------------------------------------------------------

    /// The avatar and the cloth as triangles for the rasterizer, the cloth in its fabrics'
    /// colours.
    fn picture_triangles(&self) -> Vec<raster::Tri> {
        let mut tris = Vec::new();
        if self.avatar_present() {
            let s = &self.scene.collider.surface;
            for t in &s.triangles {
                tris.push(raster::Tri {
                    p: t.map(|i| s.vertices[i]),
                    rgb: [196, 190, 186],
                });
            }
        }
        let template = &self.project.template;
        let garment = &self.scene.garment;
        let x = &self.scene.state.x;
        for range in &garment.panels {
            let rgb = template
                .panels
                .iter()
                .find(|p| p.id == range.id)
                .map(|p| {
                    template
                        .fabric_appearance
                        .get(&p.fabric)
                        .cloned()
                        .unwrap_or_default()
                        .color_srgb
                })
                .unwrap_or([232, 235, 240]);
            for t in &garment.mesh.triangles[range.triangles.clone()] {
                if t.vertices.iter().all(|v| *v < x.len()) {
                    tris.push(raster::Tri {
                        p: t.vertices.map(|v| x[v]),
                        rgb,
                    });
                }
            }
        }
        tris
    }

    /// A picture of the scene from the current view, as a tool result.
    pub fn picture(&self, caption: &str) -> Result<ToolResult, String> {
        let [width, height] = self.options.picture_size;
        let png = raster::png(
            &self.picture_triangles(),
            &raster::Frame {
                yaw_degrees: self.view.0,
                pitch_degrees: self.view.1,
                width,
                height,
            },
        )?;
        Ok(ToolResult {
            content: vec![
                Content::Image {
                    data: agent::base64(&png),
                    mime_type: "image/png".into(),
                },
                Content::Text {
                    text: caption.into(),
                },
            ],
            is_error: false,
        })
    }

    fn turn_to(&mut self, view: &str) -> Result<(), String> {
        let name = match view {
            "avatar_left" => "left",
            "avatar_right" => "right",
            other => other,
        };
        self.view = raster::view_angles(name).ok_or_else(|| {
            format!(
                "No view '{view}'. They are: {}",
                raster::VIEWS.map(|(n, _)| n).join(", ")
            )
        })?;
        Ok(())
    }

    fn camera_json(&self) -> Value {
        json!({
            "yaw_degrees": (self.view.0 * 10.).round() / 10.,
            "pitch_degrees": (self.view.1 * 10.).round() / 10.,
            "orthographic": true,
            "note": "Headless pictures are orthographic and framed to fit the scene",
        })
    }

    // --- The tools -----------------------------------------------------------------------

    /// Runs tool `name` with `args`, as the window would.
    pub fn call_tool(&mut self, name: &str, args: &Value) -> ToolResult {
        if let Some(answer) = agent_base::answer_without_window(name, args) {
            return answer;
        }
        if let Some((_, why)) = WINDOW_ONLY.iter().find(|(n, _)| *n == name) {
            return ToolResult::error(format!(
                "'{name}' is not available in a headless session: {why}."
            ));
        }
        if let Some(refusal) = self.refuse_while_blocked(name) {
            return ToolResult::error(refusal);
        }
        let result = match name {
            "scene_summary" => Ok(ToolResult::json(&self.scene_summary_answer(args))),
            "piece_detail" => agent_ops::piece_detail(
                &self.project.template,
                args.get("piece").and_then(Value::as_str).unwrap_or(""),
            )
            .map(|v| ToolResult::json(&v)),
            "select" => self.select(args).map(|v| ToolResult::json(&v)),
            "command_list" => Ok(ToolResult::json(&self.command_list(args))),
            "command_run" => self.command_run(args),
            "create_piece"
            | "move_points"
            | "set_segment_length"
            | "add_point"
            | "add_dart"
            | "add_pleats"
            | "piece_edit"
            | "sew"
            | "seam_edit"
            | "set_fabric_parameters" => self.plan_tool(name, args),
            "place_piece" => self.place_piece(args),
            "open_attachment" => self.open_attachment(args),
            "set_avatar" => self.set_avatar(args),
            "grading" => self.grading(args),
            "draft_garment" => self.draft_garment_tool(args),
            "garment_spec" => return self.garment_spec_tool(args),
            "set_fabric" => self.set_fabric(args),
            "set_color" => self.set_color(args),
            "simulate" => {
                let settle = args.get("until_settled").and_then(Value::as_bool) != Some(false);
                let cap = self.options.sim_seconds_cap;
                let seconds = number(args, "seconds")
                    .unwrap_or(if settle { cap } else { 5. })
                    .clamp(0.01, 60.)
                    .min(cap.max(0.01));
                return self.simulate_answer(seconds, settle, None);
            }
            "screenshot" => {
                if args.get("area").and_then(Value::as_str) == Some("window") {
                    Err(
                        "A headless session has no window to capture: this is the 3D view \
                         (area view)"
                            .into(),
                    )
                } else {
                    self.picture("The 3D view now (headless software render).")
                }
            }
            "size_chart" => Ok(ToolResult::json(&self.size_chart())),
            "save_project" => self.save_project(args),
            "export_garment" => self.export_garment(args),
            "project_notes" => self.project_notes(args),
            "edit" => self.generic_edit(args),
            "transform_piece" => self.transform_piece(args),
            "bend_segment" => agent_build::bend_segment(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "add_internal_line" => agent_build::internal_line(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "add_buttons" => {
                agent_build::buttons(&self.project.template, args).and_then(|b| self.apply_build(b))
            }
            "add_trim" => agent_build::add_trim(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "add_detail" => agent_build::add_detail(&self.project.template, args)
                .and_then(|b| self.apply_build(b)),
            "set_sleeve" => self.set_sleeve(args),
            "set_pose" => self.set_pose(args),
            "pose_joints" => self.pose_joints(args),
            "pin" => self.pin(args),
            "simulation_settings" => self.simulation_settings(args),
            "camera" => self.camera(args),
            "avatar_maker" => self.avatar_maker(args),
            "measure_fabric" => self.measure_fabric(args),
            "points_of_measure" => self.points_of_measure(args),
            "measure" => self.measure(args),
            "check_garment" => {
                let full = self.garment_check();
                let report = if args.get("details").and_then(Value::as_bool) == Some(true) {
                    full
                } else {
                    agent_check::brief(&full)
                };
                match args.get("view").and_then(Value::as_str) {
                    Some(view) => self.turn_to(view).and_then(|()| {
                        let mut shot =
                            self.picture("The 3D view now (headless software render).")?;
                        shot.content.insert(
                            0,
                            Content::Text {
                                text: report.to_string(),
                            },
                        );
                        Ok(shot)
                    }),
                    None => Ok(ToolResult::json(&report)),
                }
            }
            other => Err(format!("unknown tool '{other}'")),
        };
        result.unwrap_or_else(ToolResult::error)
    }

    /// Tools that build on the garment wait while cloth starts inside cloth.
    fn refuse_while_blocked(&self, name: &str) -> Option<String> {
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
            "add_internal_line",
            "bend_segment",
            "pin",
            "set_fabric",
            "set_fabric_parameters",
            "set_color",
            "measure_fabric",
            "grading",
            "points_of_measure",
            "export_garment",
        ];
        if !BUILD.contains(&name) {
            return None;
        }
        let problem = self.start_problem()?;
        Some(format!(
            "Not now: cloth starts inside other cloth or the body ({problem}), so the simulation \
             cannot run. Clear that first: command_run edit.undo, move that piece clear \
             (place_piece, transform_piece, set_sleeve) or command_run simulation.reset; then \
             go on."
        ))
    }

    /// scene_summary: whole the first time (or with full: true), then only what changed.
    fn scene_summary_answer(&mut self, args: &Value) -> Value {
        let now = self.scene_summary();
        let full = args.get("full").and_then(Value::as_bool) == Some(true);
        let mut answer = match self.last_summary.replace(now.clone()) {
            Some(before) if !full => agent_base::scene_diff(&before, &now),
            _ => now,
        };
        if args.get("lists").and_then(Value::as_bool) == Some(true) {
            answer["lists"] = json!({
                "arrangement_points": self.arrangement_anchor_ids(),
                "library_presets": agent::avatar_preset_ids(),
                "pose_presets": crate::avatar_rig::PRESETS,
                "fabric_presets": crate::fabrics::PRESETS
                    .iter()
                    .map(|p| json!({"id": p.id, "name": p.name}))
                    .collect::<Vec<_>>(),
            });
        }
        answer
    }

    fn select(&mut self, args: &Value) -> Result<Value, String> {
        let template = &self.project.template;
        if args.get("clear").and_then(Value::as_bool) == Some(true) {
            self.selection = Selection::default();
        }
        if let Some(ids) = args.get("pieces").and_then(Value::as_array) {
            self.selection.pieces = ids
                .iter()
                .map(|v| {
                    agent_ops::find_piece(template, v.as_str().unwrap_or("")).map(|p| p.id.clone())
                })
                .collect::<Result<_, _>>()?;
            self.selection.segment = None;
            self.selection.point = None;
            self.selection.seam = None;
        }
        if let Some(key) = args.get("piece").and_then(Value::as_str) {
            let panel = agent_ops::find_piece(template, key)?;
            let id = panel.id.clone();
            let next_segment = if let Some(segment) = args.get("segment").and_then(Value::as_str) {
                let known = panel.polygon.as_ref().is_some_and(|q| {
                    q.edges.iter().any(|e| e == segment) || q.lines.iter().any(|l| l.id == segment)
                });
                if !known {
                    return Err(format!(
                        "Piece {id} has no segment or internal line '{segment}': see piece_detail"
                    ));
                }
                Some((id.clone(), segment.to_owned()))
            } else {
                None
            };
            let next_point = if let Some(k) = args.get("point").and_then(Value::as_u64) {
                let n = panel.polygon.as_ref().map_or(0, |q| q.points.len());
                if k as usize >= n {
                    return Err(format!(
                        "Piece {id} has points 0 to {}",
                        n.saturating_sub(1)
                    ));
                }
                Some((id.clone(), k as usize))
            } else {
                None
            };
            self.selection.segment = next_segment;
            self.selection.point = next_point;
            self.selection.seam = None;
            self.selection.pieces = vec![id];
        }
        if let Some(seam) = args.get("seam").and_then(Value::as_str) {
            if !template.seams.iter().any(|s| s.id == seam) {
                return Err(format!("No seam '{seam}': see scene_summary"));
            }
            self.selection.seam = Some(seam.to_owned());
        }
        Ok(self.selection_json())
    }

    fn command_list(&self, args: &Value) -> Value {
        let words: Vec<String> = args
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let commands: Vec<Value> = COMMANDS
            .iter()
            .filter(|(key, label)| {
                let text = format!("{key} {label}").to_lowercase();
                words.iter().all(|w| text.contains(w.as_str()))
            })
            .map(|(key, label)| {
                let available = match *key {
                    "edit.undo" => self.history.can_undo(),
                    "edit.redo" => self.history.can_redo(),
                    _ => true,
                };
                json!({"key": key, "label": label, "available_now": available})
            })
            .collect();
        json!({
            "commands": commands,
            "note": "Headless session: only the commands that need no window are listed. The \
                     window has many more (menus, dialogs, mouse tools).",
        })
    }

    fn command_run(&mut self, args: &Value) -> Result<ToolResult, String> {
        let key = args
            .get("key")
            .and_then(Value::as_str)
            .ok_or("command_run needs a key")?;
        if let Some(target) = args.get("target") {
            self.select(target)?;
        }
        let done = match key {
            "edit.undo" | "edit.redo" => {
                let redo = key == "edit.redo";
                let clear_before = self.start_problem().is_none();
                self.undo(redo)?;
                let mut note = String::new();
                if clear_before && let Some(problem) = self.start_problem() {
                    let touched: Vec<String> = self
                        .project
                        .template
                        .panels
                        .iter()
                        .map(|p| p.id.clone())
                        .collect();
                    self.separate_for_panels(&touched);
                    if self.start_problem().is_some() {
                        note = format!(
                            " Note: an initial overlap remains ({problem}); undo once more, move \
                             that piece clear, or run simulation.reset before simulating."
                        );
                    }
                }
                format!("{}.{note}", self.status)
            }
            "simulation.reset" => self.reset_simulation()?,
            k if k.starts_with("view.") => {
                self.turn_to(&k["view.".len()..])?;
                format!(
                    "View turned: {}",
                    serde_json::to_string(&self.camera_json()).unwrap_or_default()
                )
            }
            other => {
                return Err(format!(
                    "'{other}' is not available in a headless session. Commands here: {}",
                    COMMANDS
                        .iter()
                        .map(|(k, _)| *k)
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        };
        Ok(ToolResult::text(format!("Ran {key}. {done}")))
    }

    /// Lays every piece out again from its arrangement, checked to start clear first.
    fn reset_simulation(&mut self) -> Result<String, String> {
        use crate::garment::sdf_arrange::{self, ArrangeOptions};
        let mut project = self.project.clone();
        project.state = None;
        project.mesh_signature = None;
        project.prearrange = false;
        let mut scene = project.compile()?;
        let surface = scene.collider.surface.clone();
        if VbdSolver::new(scene.garment.clone(), Some(&surface), &scene.state).is_err() {
            let collider = (!project.avatar_removed && !surface.vertices.is_empty())
                .then_some(scene.collider.as_ref());
            let mut opts = ArrangeOptions::from_contact_radius(self.settings.contact.radius);
            opts.max_wall_time = Some(Duration::from_millis(1500));
            if let Ok(report) = sdf_arrange::separate_for_ogc(
                &project.template,
                &scene.garment,
                &mut scene.state,
                collider,
                &[],
                opts,
            ) && report.cleared
            {
                scene.state.v.fill(DVec3::ZERO);
            }
        }
        if let Err(e) = VbdSolver::new(scene.garment.clone(), Some(&surface), &scene.state) {
            return Err(format!(
                "Resetting would make pieces overlap in their flat starting spots ({}), so the \
                 drape was kept",
                name_faces_in(&scene.garment, &scene.state.x, &e)
            ));
        }
        self.project = project;
        self.scene = scene;
        self.simulation_error = None;
        self.status = "Laid out again · run to assemble the seams".into();
        Ok(self.status.clone())
    }

    fn plan_tool(&mut self, tool: &str, args: &Value) -> Result<ToolResult, String> {
        let mut edited: Vec<String> = Vec::new();
        if let Some(p) = args.get("piece").and_then(Value::as_str)
            && let Ok(found) = agent_ops::find_piece(&self.project.template, p)
        {
            edited.push(found.id.clone());
        }
        for item in args
            .get("pieces")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(p) = item.as_str()
                && let Ok(found) = agent_ops::find_piece(&self.project.template, p)
                && !edited.contains(&found.id)
            {
                edited.push(found.id.clone());
            }
        }
        let plan = agent_ops::plan(&self.project.template, tool, args)?;
        let name = plan.history_name.unwrap_or_else(|| plan.command.name());
        let clear_before = self.start_problem().is_none();
        if let Err(mut error) = self.edit_named(plan.command, name) {
            if tool == "move_points" && error.contains("unequal lengths") {
                error.push_str(
                    ". The segment is sewn to another piece: move the same points of both in \
                     one call, with pieces [this piece, the other] instead of piece",
                );
            }
            return Err(error);
        }
        self.guard_change_for(clear_before, true, &edited)?;
        Ok(ToolResult::text(plan.done))
    }

    fn place_piece(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::garment::arrangement;
        let piece = agent_ops::find_piece(
            &self.project.template,
            args.get("piece").and_then(Value::as_str).unwrap_or(""),
        )?
        .clone();
        let anchor = args
            .get("anchor")
            .and_then(Value::as_str)
            .ok_or("Name an arrangement point (scene_summary with lists true names them)")?;
        let sidecar = self.arrangement_sidecar().ok_or(
            "This avatar has no arrangement points (none ship with it and its shape does not \
             allow estimating them)",
        )?;
        let chosen = sidecar
            .set
            .anchors
            .iter()
            .find(|a| a.id == anchor)
            .cloned()
            .ok_or_else(|| {
                let ids: Vec<&str> = sidecar.set.anchors.iter().map(|a| a.id.as_str()).collect();
                format!(
                    "No arrangement point '{anchor}'. They are: {}",
                    ids.join(", ")
                )
            })?;
        let clearance = number(args, "clearance_cm")
            .map(|c| c / 100.)
            .unwrap_or(chosen.clearance_m);
        let wrap = args
            .get("wrap")
            .and_then(Value::as_bool)
            .unwrap_or(chosen.wrap);
        let frame = sidecar.frame(anchor)?;
        let outline = arrangement::rest_outline(&piece);
        let surface = self.scene.collider.surface.clone();
        let max_wrap = wrap.then_some(chosen.max_wrap_degrees);
        let mut candidates = Vec::new();
        if max_wrap.is_some() {
            candidates.push(arrangement::arrange_elliptical(
                &outline,
                &frame,
                clearance,
                max_wrap,
                Some(&surface),
            ));
        }
        candidates.push(arrangement::arrange(
            &outline,
            &frame,
            clearance,
            max_wrap,
            Some(&surface),
        ));
        let clear_before = self.start_problem().is_none();
        let mut last = "No arrangement".to_owned();
        for candidate in candidates {
            let arranged = match candidate {
                Ok(a) => a,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let command = Command::Arrange {
                panel: piece.id.clone(),
                placement: arranged.placement.clone(),
                wrap: arranged.wrap,
            };
            let edit = match authoring::apply(&self.project.template, command.clone()) {
                Ok(e) => e,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let state = edit.state_after(&self.scene.garment, &self.scene.state);
            match crate::avatar::diagnostics::check_vbd_initialization(
                Arc::new(edit.garment),
                &surface,
                &state,
            ) {
                Ok(()) => {
                    self.edit(command)?;
                    self.guard_change_for(clear_before, true, std::slice::from_ref(&piece.id))?;
                    return Ok(ToolResult::text(format!(
                        "Placed on “{}”: {:.0} mm from the skin, {}. Initialization check passed.",
                        chosen.label,
                        clearance * 1000.,
                        if arranged.wrap.is_some() {
                            "wrapped"
                        } else {
                            "flat"
                        }
                    )));
                }
                Err(e) => {
                    last = format!(
                        "Not placed: the panel would start intersecting ({e}). Increase the \
                         clearance or choose another anchor."
                    )
                }
            }
        }
        Err(last)
    }

    /// open_attachment: a picture the session was given as attached (`HeadlessOptions::
    /// attachments`), by its file name or its listed path, as an image the model can look at.
    /// Only those files: a model cannot read other pictures on the disk through it, as in the
    /// window, where only the files the person attached open.
    fn open_attachment(&mut self, args: &Value) -> Result<ToolResult, String> {
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let path = self
            .options
            .attachments
            .iter()
            .find(|p| {
                p.file_name().is_some_and(|n| n.to_string_lossy() == name)
                    || p.to_string_lossy() == name
            })
            .cloned()
            .ok_or_else(|| {
                let names: Vec<String> = self
                    .options
                    .attachments
                    .iter()
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect();
                format!(
                    "No attached file '{name}'. Attached: {}",
                    if names.is_empty() {
                        "nothing".into()
                    } else {
                        names.join(", ")
                    }
                )
            })?;
        let attachment = crate::attachments::from_path(&path);
        let Some(png) = attachment.picture() else {
            return Err(format!(
                "'{}' is not a picture a headless session can open: {}. Patterns and 3D models \
                 are imported in the window",
                path.display(),
                attachment.describe()
            ));
        };
        Ok(ToolResult {
            content: vec![
                Content::Image {
                    data: png.to_owned(),
                    mime_type: "image/png".into(),
                },
                Content::Text {
                    text: format!("The attached picture {}.", attachment.describe()),
                },
            ],
            is_error: false,
        })
    }

    fn draft_garment_tool(&mut self, args: &Value) -> Result<ToolResult, String> {
        let overrides: BTreeMap<String, f64> = args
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
        let add = args.get("mode").and_then(Value::as_str) != Some("replace")
            && !self.project.template.panels.is_empty();
        let clear_before = self.start_problem().is_none();
        let sigs = self.panel_signatures();
        let text = self.draft(kind, from_avatar, &overrides, add)?;
        if add {
            let added = self.changed_panels_since(&sigs);
            self.guard_change_for(clear_before, true, &added)?;
        } else {
            self.spread_board();
        }
        Ok(ToolResult::text(text))
    }

    /// Drafts a base garment from the avatar's measurements (or the drafting windows'
    /// defaults), with `overrides` in cm, instead of the garment there or worn over it.
    pub fn draft(
        &mut self,
        kind: &str,
        from_avatar: bool,
        overrides: &BTreeMap<String, f64>,
        add: bool,
    ) -> Result<String, String> {
        let measured = || measure(&self.project.avatar_path);
        let (template, used) = match kind {
            "tshirt" => {
                let d = presets::TshirtMeasurements::default();
                let mut base = cm_of([
                    d.bust_m,
                    d.hip_m,
                    d.ease_m,
                    d.length_m,
                    d.shoulder_m,
                    d.sleeve_m,
                    d.cuff_m,
                    d.top_m,
                ]);
                if from_avatar {
                    let m = measured()?;
                    let (l, r) = (
                        joint(&m, "joint-l-shoulder")?,
                        joint(&m, "joint-r-shoulder")?,
                    );
                    base[0] = m.now.bust_m * 100.;
                    base[1] = m.now.hip_m * 100.;
                    base[3] = 66. * m.now.height_m / 1.75;
                    base[4] = (l.distance(r) + 0.08) * 100.;
                    base[7] = (l.y.max(r.y) + 0.09) * 100.;
                    base = base.map(|x| (x * 10.).round() / 10.);
                }
                let v = with_overrides(base, &SHIRT_FIELDS, overrides)?;
                let m = v.map(|x| x / 100.);
                let t = presets::tshirt(
                    &presets::TshirtMeasurements {
                        bust_m: m[0],
                        hip_m: m[1],
                        ease_m: m[2],
                        length_m: m[3],
                        shoulder_m: m[4],
                        sleeve_m: m[5],
                        cuff_m: m[6],
                        top_m: m[7],
                    },
                    2,
                )
                .map_err(|e| format!("{e} (cm: {})", listed(&SHIRT_FIELDS, &v)))?;
                (t, listed(&SHIRT_FIELDS, &v))
            }
            "skirt" => {
                let d = presets::SkirtMeasurements::default();
                let mut base = cm_of([
                    d.waist_m,
                    d.hip_m,
                    d.ease_m,
                    d.hip_depth_m,
                    d.length_m,
                    d.flare_m,
                    d.waist_height_m,
                ]);
                if from_avatar {
                    let m = measured()?;
                    let [_, waist_y, hip_y] =
                        crate::avatar_shape::girth_heights(&m.body, &m.joints)?;
                    base[0] = m.now.waist_m * 100.;
                    base[1] = m.now.hip_m * 100.;
                    base[3] = (waist_y - hip_y) * 100.;
                    base[4] = 55. * m.now.height_m / 1.75;
                    base[6] = waist_y * 100.;
                    base = base.map(|x| (x * 10.).round() / 10.);
                }
                let v = with_overrides(base, &SKIRT_FIELDS, overrides)?;
                let m = v.map(|x| x / 100.);
                let t = presets::skirt(
                    &presets::SkirtMeasurements {
                        waist_m: m[0],
                        hip_m: m[1],
                        ease_m: m[2],
                        hip_depth_m: m[3],
                        length_m: m[4],
                        flare_m: m[5],
                        waist_height_m: m[6],
                    },
                    2,
                )
                .map_err(|e| format!("{e} (cm: {})", listed(&SKIRT_FIELDS, &v)))?;
                (t, listed(&SKIRT_FIELDS, &v))
            }
            "trousers" => {
                let d = presets::TrousersMeasurements::default();
                let mut base = cm_of([
                    d.waist_m,
                    d.hip_m,
                    d.ease_m,
                    d.hip_depth_m,
                    d.rise_m,
                    d.length_m,
                    d.hem_m,
                    d.waist_height_m,
                ]);
                if from_avatar {
                    let m = measured()?;
                    let waist = joint(&m, "joint-spine-3")?;
                    let leg = joint(&m, "joint-l-upper-leg")?;
                    let ankle =
                        joint(&m, "joint-l-ankle").or_else(|_| joint(&m, "joint-l-foot"))?;
                    base[0] = m.now.waist_m * 100.;
                    base[1] = m.now.hip_m * 100.;
                    base[3] = (waist.y - leg.y + 0.03) * 100.;
                    base[4] = (waist.y - leg.y + 0.12) * 100.;
                    base[5] = (waist.y - ankle.y - 0.02) * 100.;
                    base[7] = (waist.y + 0.01) * 100.;
                    base = base.map(|x| (x * 10.).round() / 10.);
                }
                let v = with_overrides(base, &TROUSERS_FIELDS, overrides)?;
                let m = v.map(|x| x / 100.);
                let t = presets::trousers(
                    &presets::TrousersMeasurements {
                        waist_m: m[0],
                        hip_m: m[1],
                        ease_m: m[2],
                        hip_depth_m: m[3],
                        rise_m: m[4],
                        length_m: m[5],
                        hem_m: m[6],
                        waist_height_m: m[7],
                    },
                    2,
                )
                .map_err(|e| format!("{e} (cm: {})", listed(&TROUSERS_FIELDS, &v)))?;
                (t, listed(&TROUSERS_FIELDS, &v))
            }
            "dress" => {
                let d = presets::DressMeasurements::default();
                let base = if from_avatar {
                    let m = measured()?;
                    let (l, r) = (
                        joint(&m, "joint-l-shoulder")?,
                        joint(&m, "joint-r-shoulder")?,
                    );
                    let scale = m.now.height_m / 1.75;
                    cm_of([
                        m.now.bust_m,
                        m.now.hip_m,
                        d.ease_m,
                        d.length_m * scale,
                        l.distance(r) + 0.03,
                        d.hip_depth_m * scale,
                        d.flare_m,
                        l.y.max(r.y) + 0.09,
                    ])
                } else {
                    cm_of([
                        d.bust_m,
                        d.hip_m,
                        d.ease_m,
                        d.length_m,
                        d.shoulder_m,
                        d.hip_depth_m,
                        d.flare_m,
                        d.top_m,
                    ])
                };
                let v = with_overrides(base, &DRESS_FIELDS, overrides)?;
                let m = v.map(|x| x / 100.);
                let t = presets::dress(
                    &presets::DressMeasurements {
                        bust_m: m[0],
                        hip_m: m[1],
                        ease_m: m[2],
                        length_m: m[3],
                        shoulder_m: m[4],
                        hip_depth_m: m[5],
                        flare_m: m[6],
                        top_m: m[7],
                    },
                    2,
                )
                .map_err(|e| format!("{e} (cm: {})", listed(&DRESS_FIELDS, &v)))?;
                (t, listed(&DRESS_FIELDS, &v))
            }
            "shirt" => {
                let s = presets::ShirtMeasurements::default();
                let (base, arms) = if from_avatar {
                    let m = measured()?;
                    let mut arms = [
                        [joint(&m, "joint-l-shoulder")?, joint(&m, "joint-l-elbow")?],
                        [joint(&m, "joint-r-shoulder")?, joint(&m, "joint-r-elbow")?],
                    ];
                    if arms[0][0].x < arms[1][0].x {
                        arms.swap(0, 1);
                    }
                    let now = m.now;
                    let scale = now.height_m / 1.75;
                    (
                        cm_of([
                            now.bust_m,
                            now.hip_m,
                            s.ease_m,
                            s.length_m * scale,
                            arms[0][0].distance(arms[1][0]) + 0.05,
                            s.upper_arm_m * now.bust_m / 0.88,
                            s.sleeve_m * scale,
                            s.cuff_m * now.bust_m / 0.88,
                            arms[0][0].y.max(arms[1][0].y) + 0.09,
                        ]),
                        arms,
                    )
                } else {
                    (
                        cm_of([
                            s.bust_m,
                            s.hip_m,
                            s.ease_m,
                            s.length_m,
                            s.shoulder_m,
                            s.upper_arm_m,
                            s.sleeve_m,
                            s.cuff_m,
                            s.top_m,
                        ]),
                        s.arms,
                    )
                };
                let v = with_overrides(base, &BLOUSE_FIELDS, overrides)?;
                let m = v.map(|x| x / 100.);
                let body = self.scene.collider.surface.vertices.clone();
                let t = presets::shirt_around(
                    &presets::ShirtMeasurements {
                        bust_m: m[0],
                        hip_m: m[1],
                        ease_m: m[2],
                        length_m: m[3],
                        shoulder_m: m[4],
                        upper_arm_m: m[5],
                        sleeve_m: m[6],
                        cuff_m: m[7],
                        top_m: m[8],
                        arms,
                    },
                    2,
                    (!self.project.avatar_removed).then_some(body.as_slice()),
                )
                .map_err(|e| format!("{e} (cm: {})", listed(&BLOUSE_FIELDS, &v)))?;
                (t, listed(&BLOUSE_FIELDS, &v))
            }
            other => {
                return Err(format!(
                    "unknown garment kind '{other}': {}",
                    agent::GARMENT_KINDS.join(", ")
                ));
            }
        };
        let mut template = template;
        let fabric = agent_build::cut_from_fitting_fabric(&mut template, kind);
        let used = format!("{used}. Fabric: {fabric}, not coloured yet (off-white)");
        if add {
            let word = if kind == "tshirt" { "t-shirt" } else { kind };
            let done = self.wear_over(template, word)?;
            return Ok(format!("Drafted a {word} (cm): {used}. {done}"));
        }
        let mut project = FittingProject::basic_on_avatar_of(&self.project, GarmentKind::Tshirt, 2);
        project.template = template;
        project.avatar_pose = self.project.avatar_pose.clone();
        project.scene_objects = self.project.scene_objects.clone();
        project.assistant_notes = self.project.assistant_notes.clone();
        self.load(project)?;
        let garment = match kind {
            "tshirt" => "a t-shirt",
            "shirt" => "a shirt with set-in sleeves",
            "dress" => "a dress",
            "skirt" => "a skirt",
            _ => "trousers",
        };
        let mut report = format!("Drafted {garment} (cm): {used}");
        if let Err(e) = crate::avatar::diagnostics::check_vbd_initialization(
            self.scene.garment.clone(),
            &self.scene.collider.surface,
            &self.scene.state,
        ) {
            report.push_str(&format!(". Warning: it starts touching the body ({e})"));
        }
        Ok(report)
    }

    /// A drafted garment worn over the one on the avatar: one undo step.
    fn wear_over(&mut self, incoming: GarmentTemplate, garment: &str) -> Result<String, String> {
        let body = Arc::clone(&self.scene.collider.surface);
        let axis = if body.vertices.is_empty() {
            DVec3::ZERO
        } else {
            body.vertices.iter().copied().sum::<DVec3>() / body.vertices.len() as f64
        };
        let (draped, state) = (self.scene.garment.clone(), self.scene.state.clone());
        let contact = self.settings.contact.clone();
        let draped_now = self.live().simulated;
        let (build, _) = agent_build::wear_over(
            &self.project.template,
            &incoming,
            garment,
            axis,
            draped_now,
            &mut |edit, added| {
                agent_build::starts_clear(edit, added, &draped, &state, &body, &contact)
            },
        )?;
        self.edit_sequence(build.commands, &build.names, build.history_name)?;
        self.selection = Selection::default();
        Ok(build.done)
    }

    /// Pieces drawn on top of each other on the board move apart: one undo step, board only.
    fn spread_board(&mut self) {
        let mut spread = self.project.template.clone();
        let ids: Vec<String> = spread.panels.iter().map(|p| p.id.clone()).collect();
        agent_build::spread_on_board(&mut spread, &ids);
        let commands: Vec<Command> = spread
            .panels
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                p.layout_2d != self.project.template.panels[*i].layout_2d
                    && p.layout_2d != Some(authoring::layout(&self.project.template, *i))
            })
            .map(|(_, p)| Command::BoardTransform {
                panel: p.id.clone(),
                origin: p.layout_2d.unwrap_or_default(),
                rotation_degrees: p.layout_rotation_degrees,
            })
            .collect();
        if !commands.is_empty() {
            let _ = self.edit_sequence(commands, &[], "Spread on board");
        }
    }

    /// garment_spec's build without its drape: the garment `spec` describes, drafted for this
    /// avatar, sewn and placed around it, instead of the pieces there or (`add`) over them.
    pub fn build_spec(
        &mut self,
        spec: &garment_spec::GarmentSpec,
        add: bool,
    ) -> Result<String, String> {
        let m = measure(&self.project.avatar_path)?;
        let body = garment_spec::Body::measure(&m.body, &m.joints)?;
        let vertices =
            (!self.project.avatar_removed).then(|| self.scene.collider.surface.vertices.clone());
        let built = garment_spec::compile(spec, &body, vertices.as_deref())?;
        let mut text = built.summary;
        if !built.notes.is_empty() {
            text.push_str(&format!(". Notes: {}", built.notes.join("; ")));
        }
        if add {
            let done = self.wear_over(built.template, spec.kind.word())?;
            return Ok(format!("{text}. {done}"));
        }
        let mut project = FittingProject::basic_on_avatar_of(&self.project, GarmentKind::Tshirt, 2);
        project.template = built.template;
        project.avatar_pose = self.project.avatar_pose.clone();
        project.scene_objects = self.project.scene_objects.clone();
        project.assistant_notes = self.project.assistant_notes.clone();
        self.load(project)?;
        if let Err(e) = crate::avatar::diagnostics::check_vbd_initialization(
            self.scene.garment.clone(),
            &self.scene.collider.surface,
            &self.scene.state,
        ) {
            text.push_str(&format!(". Warning: it starts touching the body ({e})"));
        }
        Ok(text)
    }

    /// garment_spec: built, spread on the board, draped until it rests (CPU) and checked.
    fn garment_spec_tool(&mut self, args: &Value) -> ToolResult {
        let mut fields = args.as_object().cloned().unwrap_or_default();
        let mode = fields.remove("mode");
        let spec = match serde_json::from_value::<garment_spec::GarmentSpec>(Value::Object(fields))
        {
            Ok(s) => s,
            Err(e) => return ToolResult::error(format!("The garment spec: {e}")),
        };
        let add = mode.as_ref().and_then(Value::as_str) != Some("replace")
            && !self.project.template.panels.is_empty();
        let clear_before = self.start_problem().is_none();
        let sigs = self.panel_signatures();
        let built = self.build_spec(&spec, add).and_then(|text| {
            if add {
                let added = self.changed_panels_since(&sigs);
                self.guard_change_for(clear_before, true, &added)?;
            } else {
                self.spread_board();
            }
            Ok(text)
        });
        match built {
            Err(e) => ToolResult::error(e),
            Ok(text) => {
                let cap = self.options.sim_seconds_cap;
                self.simulate_answer(cap, true, Some(text))
            }
        }
    }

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

    fn set_fabric(&mut self, args: &Value) -> Result<ToolResult, String> {
        let id = args.get("preset").and_then(Value::as_str).unwrap_or("");
        let preset = crate::fabrics::PRESETS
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
            self.edit(Command::Fabric {
                panel: panel.clone(),
                name: name.clone(),
                properties: preset.properties(),
                all_panels: every,
                provenance: Some(FabricProvenance::preset(preset.id)),
            })?;
        }
        Ok(ToolResult::text(format!(
            "{} on {} piece(s). Indicative values: calibrate on the real fabric.",
            preset.name,
            pieces.len()
        )))
    }

    fn set_color(&mut self, args: &Value) -> Result<ToolResult, String> {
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
            self.edit(Command::FabricAppearance {
                fabric: fabric.clone(),
                appearance: Some(appearance),
            })?;
        }
        Ok(ToolResult::text(format!(
            "Coloured {} fabric(s) rgb({r}, {g}, {b}); every piece of the same fabric changes too.",
            fabrics.len()
        )))
    }

    fn save_project(&mut self, args: &Value) -> Result<ToolResult, String> {
        let dir = self.options.documents_dir.clone();
        let path = agent::project_copy_path(
            &dir,
            args.get("name").and_then(Value::as_str).unwrap_or(""),
            args.get("overwrite").and_then(Value::as_bool) == Some(true),
        )?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut copy = self.project.clone();
        copy.state = Some(self.scene.state.clone());
        copy.simulation = Some(self.settings.clone());
        copy.save(&path)?;
        let own = match &self.path {
            Some(p) => format!("the open project is still tied to {}", p.display()),
            None => "the open project still has no file of its own".to_owned(),
        };
        Ok(ToolResult::text(format!(
            "Saved a copy at {}; {own}.",
            path.display()
        )))
    }

    fn export_garment(&mut self, args: &Value) -> Result<ToolResult, String> {
        let name = agent::plain_name(args.get("name").and_then(Value::as_str).unwrap_or(""))?;
        let dir = self.options.documents_dir.clone();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let images: Vec<(String, PathBuf)> = self
            .project
            .image_assets
            .iter()
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        let path = match args.get("format").and_then(Value::as_str) {
            Some("obj") => {
                let stem = agent::strip_case_insensitive_suffix(&name, ".obj");
                let path = dir.join(format!("{stem}.obj"));
                let scene = crate::obj_export::ObjScene {
                    template: &self.project.template,
                    garment: &self.scene.garment,
                    state: &self.scene.state,
                    images: &images,
                    avatar: None,
                    atlas: None,
                };
                crate::obj_export::write(&scene, &crate::obj_export::ObjOptions::default(), &path)?;
                path
            }
            Some("glb") => {
                let stem = agent::strip_case_insensitive_suffix(&name, ".glb");
                let path = dir.join(format!("{stem}.glb"));
                let scene = crate::gltf_export::GltfScene {
                    template: &self.project.template,
                    garment: &self.scene.garment,
                    state: &self.scene.state,
                    images: &images,
                    avatar: None,
                    take: None,
                };
                crate::gltf_export::write(&scene, &path)?;
                path
            }
            other => return Err(format!("unknown format {other:?}: obj or glb")),
        };
        Ok(ToolResult::text(format!("Exported {}", path.display())))
    }

    fn project_notes(&mut self, args: &Value) -> Result<ToolResult, String> {
        let notes = &mut self.project.assistant_notes;
        if let Some(k) = args.get("remove").and_then(Value::as_u64) {
            let k = k as usize;
            if k == 0 || k > notes.len() {
                return Err(format!("There is no note {k}: there are {}", notes.len()));
            }
            notes.remove(k - 1);
            self.dirty = true;
        }
        if let Some(add) = args
            .get("add")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            if notes.len() >= 20 {
                return Err("A project keeps at most 20 notes: remove one first".into());
            }
            let add: String = add.chars().take(200).collect();
            if !notes.contains(&add) {
                notes.push(add);
                self.dirty = true;
            }
        }
        let numbered: Vec<String> = notes
            .iter()
            .enumerate()
            .map(|(k, n)| format!("{}. {n}", k + 1))
            .collect();
        Ok(ToolResult::json(&json!({ "notes": numbered })))
    }

    fn generic_edit(&mut self, args: &Value) -> Result<ToolResult, String> {
        let op = args
            .get("op")
            .and_then(Value::as_str)
            .ok_or("edit needs op (edit_ops lists them)")?;
        let fields = args.get("fields").cloned().unwrap_or(Value::Null);
        let command = agent_edit::parse(op, &fields)?;
        let clear_before = self.start_problem().is_none();
        self.edit(command)
            .map_err(|e| format!("{op} was refused: {e}"))?;
        self.guard_change_for(clear_before, true, &[])?;
        Ok(ToolResult::text(format!(
            "{op} applied (undoable). {}",
            self.status
        )))
    }

    fn transform_piece(&mut self, args: &Value) -> Result<ToolResult, String> {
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

    fn arms(&self) -> Result<[[DVec3; 2]; 2], String> {
        let m = measure(&self.project.avatar_path)?;
        let mut arms = [
            [joint(&m, "joint-l-shoulder")?, joint(&m, "joint-l-elbow")?],
            [joint(&m, "joint-r-shoulder")?, joint(&m, "joint-r-elbow")?],
        ];
        if arms[0][0].x < arms[1][0].x {
            arms.swap(0, 1);
        }
        Ok(arms)
    }

    fn set_sleeve(&mut self, args: &Value) -> Result<ToolResult, String> {
        if self.project.avatar_removed {
            return Err("A sleeve is set on the avatar's arm: there is no avatar".into());
        }
        let arms = self.arms()?;
        let body = self.scene.collider.surface.vertices.clone();
        let build = agent_build::set_sleeve(&self.project.template, args, arms, Some(&body))?;
        self.apply_build(build)
    }

    fn current_pose(&self) -> Result<AvatarPose, String> {
        match &self.project.avatar_pose {
            Some(p) => Ok(p.clone()),
            None => AvatarPose::from_sidecar(&self.project.avatar_path),
        }
    }

    /// Puts the avatar in `pose`. Headless, the avatar moves at once (the window moves it
    /// gradually while the cloth follows): the drape restarts from the arrangement, and the
    /// pose is taken back if the cloth would then start inside the body.
    fn apply_pose(&mut self, pose: AvatarPose) -> Result<String, String> {
        if self.project.avatar_removed {
            return Err("There is no avatar to pose".into());
        }
        let mut project = self.project.clone();
        project.avatar_pose = Some(pose);
        project.state = None;
        project.mesh_signature = None;
        let scene = project.compile()?;
        if !scene.state.x.is_empty()
            && let Err(e) = VbdSolver::new(
                scene.garment.clone(),
                Some(&scene.collider.surface),
                &scene.state,
            )
        {
            return Err(format!(
                "That pose would make cloth start inside the body ({}), so the avatar was put \
                 back.",
                name_faces_in(&scene.garment, &scene.state.x, &e)
            ));
        }
        let draped = self.live().simulated;
        self.project = project;
        self.scene = scene;
        self.simulation_error = None;
        self.dirty = true;
        Ok(if draped {
            "Posed at once (headless sessions do not move the avatar gradually): the drape \
             restarts from the arrangement, simulate again."
                .into()
        } else {
            "Posed. The drape restarts from the arrangement: simulate again.".into()
        })
    }

    fn set_pose(&mut self, args: &Value) -> Result<ToolResult, String> {
        let name = args.get("pose").and_then(Value::as_str).unwrap_or("");
        let preset = crate::avatar_rig::preset(name).ok_or_else(|| {
            format!(
                "No pose '{name}'. They are: {}",
                crate::avatar_rig::PRESETS.join(", ")
            )
        })?;
        let mut pose = self.current_pose()?;
        pose.pose = preset;
        self.apply_pose(pose)
            .map(|t| ToolResult::text(format!("Posed '{name}'. {t}")))
    }

    fn pose_joints(&mut self, args: &Value) -> Result<ToolResult, String> {
        if self.project.avatar_removed {
            return Err("There is no avatar to pose".into());
        }
        let mut pose = self.current_pose()?;
        let bones = crate::avatar_rig::built_in_bone_names(&pose.joints);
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
        agent_base::change_pose(&mut pose.pose, joints, reset, &bones)?;
        let turned = pose.pose.0.clone();
        let note = self.apply_pose(pose)?;
        Ok(ToolResult::json(&json!({"turned": turned, "note": note})))
    }

    fn pin(&mut self, args: &Value) -> Result<ToolResult, String> {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let garment = self.scene.garment.clone();
        let (vertices, hold): (Vec<usize>, Option<bool>) = if action == "remove_all" {
            (
                (0..garment.authored_holds.len())
                    .filter(|v| garment.authored_holds[*v])
                    .collect(),
                Some(false),
            )
        } else {
            let panel = agent_ops::find_piece(
                &self.project.template,
                args.get("piece").and_then(Value::as_str).unwrap_or(""),
            )?
            .id
            .clone();
            let at = pair(args.get("at_cm")).ok_or("at_cm: [x, y] on the piece, cm")?;
            let radius = number(args, "radius_cm").unwrap_or(2.) / 100.;
            let vertices: Vec<usize> = garment
                .panels
                .iter()
                .find(|p| p.id == panel)
                .map(|p| {
                    p.vertices
                        .clone()
                        .filter(|v| garment.mesh.uv[*v].distance(at) <= radius)
                        .collect()
                })
                .unwrap_or_default();
            if vertices.is_empty() {
                return Err(format!(
                    "No cloth of {panel} within {:.1} cm of ({:.1}, {:.1}) cm: see piece_detail",
                    radius * 100.,
                    at.x * 100.,
                    at.y * 100.
                ));
            }
            match action {
                "add" => (vertices, Some(true)),
                "remove" => (vertices, Some(false)),
                "move" => (vertices, None),
                _ => return Err("action: add, remove, remove_all or move".into()),
            }
        };
        let mut selections: BTreeMap<String, Vec<DVec2>> = BTreeMap::new();
        for &v in &vertices {
            let Some(range) = garment.panels.iter().find(|p| p.vertices.contains(&v)) else {
                continue;
            };
            if self
                .project
                .template
                .frozen_panels
                .iter()
                .any(|f| f.panel == range.id)
            {
                continue;
            }
            let held = garment.authored_holds.get(v).copied().unwrap_or(false);
            let wanted = match hold {
                Some(true) => !held,
                Some(false) | None => held,
            };
            if wanted {
                selections
                    .entry(range.id.clone())
                    .or_default()
                    .push(garment.mesh.uv[v]);
            }
        }
        let count: usize = selections.values().map(Vec::len).sum();
        if count == 0 {
            return Err(match hold {
                Some(true) => "Those points are pinned already (or their piece is frozen)",
                _ => "No pins there",
            }
            .into());
        }
        let (edit, next, name) = match hold {
            Some(h) => {
                let (edit, next) = authoring::prepare_pin_group_edit(
                    &self.project.template,
                    &garment,
                    &self.scene.state,
                    &selections,
                    h,
                )?;
                (edit, next, if h { "Pin" } else { "Unpin" })
            }
            None => {
                let by = triple(args.get("move_cm")).ok_or("move_cm: [x, y, z] world cm")?;
                let (edit, next) = authoring::prepare_pin_move_edit(
                    &self.project.template,
                    &garment,
                    &self.scene.state,
                    &selections,
                    by,
                )?;
                (edit, next, "Move pins")
            }
        };
        VbdSolver::new(
            Arc::new(edit.garment.clone()),
            Some(&self.scene.collider.surface),
            &next,
        )?;
        self.history
            .record_named(self.project.template.clone(), name);
        self.install(edit);
        Ok(ToolResult::text(format!(
            "{name}: {count} point(s) (undoable)"
        )))
    }

    fn simulation_json(&self) -> Value {
        let s = &self.settings;
        let quality = QUALITY_PRESETS
            .iter()
            .find(|(_, dt, it)| (dt - s.dt).abs() < 1e-9 && *it == s.iterations)
            .map(|(n, ..)| n.to_lowercase());
        json!({
            "quality": quality,
            "time_step_s": s.dt,
            "iterations": s.iterations,
            "gpu": false,
            "damping": s.damping,
            "friction": s.friction,
            "collision_distance_mm": (s.contact.radius * 10000.).round() / 10.,
            "gravity_m_s2": -s.gravity.y,
            "wind_m_s": s.wind.as_ref().map(|w| (w.velocity.length() * 10.).round() / 10.),
            "floor_height_cm": s.floor.map(cm),
            "full_speed_falls": s.max_substeps > 4,
            "sim_seconds_cap": self.options.sim_seconds_cap,
            "wall_seconds_cap": self.options.wall_seconds_cap,
        })
    }

    fn simulation_settings(&mut self, args: &Value) -> Result<ToolResult, String> {
        if args.get("gpu").and_then(Value::as_bool) == Some(true) {
            return Err("A headless session simulates on the CPU only: leave gpu out".into());
        }
        if args.get("particle_distance_mm").is_some() {
            return Err(
                "Remeshing (particle_distance_mm) is set in the window; a headless session keeps \
                 each piece's meshing settings"
                    .into(),
            );
        }
        let floor = self
            .scene
            .collider
            .surface
            .vertices
            .iter()
            .map(|v| v.y)
            .fold(f64::INFINITY, f64::min);
        let changed =
            agent_base::change_simulation(&mut self.settings, args, &QUALITY_PRESETS, floor)?;
        Ok(ToolResult::json(&json!({
            "changed": changed,
            "settings": self.simulation_json(),
            "note": "Settings apply from the next simulation.",
        })))
    }

    fn camera(&mut self, args: &Value) -> Result<ToolResult, String> {
        if let Some(view) = args.get("view").and_then(Value::as_str) {
            self.turn_to(view)?;
        }
        if let Some(v) = number(args, "yaw_degrees") {
            self.view.0 = v.rem_euclid(360.);
        }
        if let Some(v) = number(args, "pitch_degrees") {
            self.view.1 = v.clamp(-89.9, 89.9);
        }
        if args.get("screenshot").and_then(Value::as_bool) == Some(true) {
            let mut shot = self.picture("The 3D view now (headless software render).")?;
            shot.content.insert(
                0,
                Content::Text {
                    text: self.camera_json().to_string(),
                },
            );
            return Ok(shot);
        }
        Ok(ToolResult::json(&self.camera_json()))
    }

    /// Writes a made body as an avatar the importer reads: the OBJ, its joints and the
    /// mannequin's arrangement points.
    fn write_avatar(
        &self,
        name: &str,
        body: &crate::avatar::SurfaceMesh,
        joints: &BTreeMap<String, DVec3>,
    ) -> Result<PathBuf, String> {
        let dir = self.options.work_dir.join(name);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let obj = dir.join("avatar.obj");
        std::fs::write(&obj, crate::avatar_animation::surface_obj(body))
            .map_err(|e| e.to_string())?;
        let landmarks: BTreeMap<&String, [f64; 3]> =
            joints.iter().map(|(id, p)| (id, p.to_array())).collect();
        std::fs::write(
            dir.join("measurements.json"),
            serde_json::to_string_pretty(&json!({ "landmarks": landmarks }))
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::write(
            dir.join("arrangement.json"),
            include_str!("../assets/makehuman/arrangement.json"),
        )
        .map_err(|e| e.to_string())?;
        Ok(obj)
    }

    /// Puts the avatar at `obj` in place of the current one; the drape restarts.
    fn install_avatar(&mut self, obj: PathBuf) -> Result<(), String> {
        let mut project = self.project.clone();
        project.avatar_path = obj;
        project.avatar_removed = false;
        project.avatar_pose = None;
        project.state = None;
        project.mesh_signature = None;
        let scene = project.compile()?;
        self.project = project;
        self.scene = scene;
        self.simulation_error = None;
        self.dirty = true;
        Ok(())
    }

    fn set_avatar(&mut self, args: &Value) -> Result<ToolResult, String> {
        if let Some(id) = args.get("preset").and_then(Value::as_str) {
            let preset = crate::avatar_look::PRESETS
                .iter()
                .find(|p| agent::avatar_preset_id(p.name) == id)
                .ok_or_else(|| {
                    format!(
                        "No avatar preset '{id}'. They are: {}",
                        agent::avatar_preset_ids().join(", ")
                    )
                })?;
            let made = crate::avatar_maker::MacroTargets::bundled()?.make(&(preset.body)())?;
            let obj = self.write_avatar(&format!("preset-{id}"), &made.surface, &made.joints)?;
            self.install_avatar(obj)?;
            return Ok(ToolResult::text(format!(
                "The avatar is now '{}' from the library (its shape; skin and hair are not drawn \
                 headless). The drape was reset: simulate again (pieces drafted for the old body \
                 may need draft_garment again).",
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
        let m = measure(&self.project.avatar_path)?;
        let target = with_overrides(body_cm(&m.now), &BODY_FIELDS, &overrides)?;
        let t = target.map(|v| v / 100.);
        let goal = crate::avatar_shape::BodyMeasurements {
            height_m: t[0],
            bust_m: t[1],
            waist_m: t[2],
            hip_m: t[3],
            arm_m: t[4],
            inseam_m: t[5],
        };
        let (surface, joints) = crate::avatar_shape::reshape(&m.body, &m.joints, &goal)?;
        let tag = target.map(|v| format!("{v:.0}")).join("-");
        let obj = self.write_avatar(&format!("shaped-{tag}"), &surface, &joints)?;
        self.install_avatar(obj)?;
        Ok(ToolResult::text(format!(
            "Avatar reshaped (cm): {}. The drape was reset: simulate again.",
            listed(&BODY_FIELDS, &target)
        )))
    }

    fn avatar_maker(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::avatar_maker::{MEASURES, MacroBody, MacroTargets};
        let mut body = agent_base::macro_body(args, MacroBody::default())?;
        let targets = MacroTargets::bundled()?;
        if let Some(cm) = number(args, "height_cm") {
            body.height = targets.height_for(&body, cm)?;
        }
        let height_cm = (targets.height_cm(&body)? * 10.).round() / 10.;
        let settings = json!({
            "height_cm": height_cm,
            "sex": if body.gender >= 0.5 { "male" } else { "female" },
            "gender": body.gender, "age_years": body.age_years, "muscle": body.muscle,
            "weight": body.weight, "height": body.height, "proportions": body.proportions,
            "measures": MEASURES.iter().zip(body.measures).map(|((n, _), v)| ((*n).to_owned(), json!(v))).collect::<serde_json::Map<_, _>>(),
        });
        if args.get("make").and_then(Value::as_bool) != Some(true) {
            return Ok(ToolResult::json(&json!({
                "settings": settings,
                "note": "Not made yet: call again with make true to build this body and use it \
                         (headless: its shape only; skin and hair are not drawn)",
            })));
        }
        let made = targets.make(&body)?;
        let tag = format!("{:016x}", {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{body:?}").hash(&mut h);
            h.finish()
        });
        let obj = self.write_avatar(&format!("made-{tag}"), &made.surface, &made.joints)?;
        self.install_avatar(obj)?;
        Ok(ToolResult::json(&json!({
            "made": true,
            "settings": settings,
            "note": "The avatar is the new body. The drape was reset: simulate again (pieces \
                     drafted for the old body may need draft_garment again).",
        })))
    }

    fn measure_fabric(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::fabric_kit;
        let m = agent_base::fabric_measurements(args)?;
        let pieces: Vec<String> = match args.get("pieces").and_then(Value::as_array) {
            Some(list) => list
                .iter()
                .map(|p| {
                    agent_ops::find_piece(&self.project.template, p.as_str().unwrap_or(""))
                        .map(|p| p.id.clone())
                })
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Measured fabric")
            .to_owned();
        let report = fabric_kit::fit(
            &m,
            fabric_kit::FitOptions::default(),
            &mut |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        )?;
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
            pieces
        };
        for panel in &targets {
            self.edit(Command::Fabric {
                panel: panel.clone(),
                name: name.clone(),
                properties: report.properties.clone(),
                all_panels: every,
                provenance: Some(FabricProvenance::measured(&m, &report.properties)),
            })?;
        }
        let friction_before = self.settings.friction;
        if let Some(mu) = report.friction {
            self.settings.friction = mu;
        }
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
            "friction_before": friction_before,
            "notes": report.notes.iter().map(|n| n.english()).collect::<Vec<_>>(),
        })))
    }

    fn size_chart(&self) -> Value {
        use crate::garment::grading::pom;
        let t = &self.project.template;
        let Some(grading) = &t.grading else {
            return json!({"graded": false,
                "note": "The garment is drawn in one size; grading create adds sizes"});
        };
        let mm = |v: f64| (v * 1e4).round() / 10.;
        let groups: Vec<Value> = grading
            .groups
            .iter()
            .map(|g| {
                let pieces: Vec<&str> = t
                    .panels
                    .iter()
                    .filter(|p| grading.group_of(&p.id).is_some_and(|x| x.id == g.id))
                    .map(|p| p.name.as_str())
                    .collect();
                json!({
                    "name": g.name,
                    "sizes": g.sizes.iter().map(|s| json!({"name": s.name, "hidden": s.hidden})).collect::<Vec<_>>(),
                    "base": g.base_name(),
                    "shown_in_3d": g.name_of(g.active()),
                    "pieces": pieces,
                })
            })
            .collect();
        let measurements: Vec<Value> = pom::table(t)
            .into_iter()
            .map(|row| {
                let group = grading.group(&row.group);
                let values: serde_json::Map<String, Value> = row
                    .values
                    .iter()
                    .map(|(s, v)| {
                        let name = group.map_or(s.as_str(), |g| g.name_of(s)).to_string();
                        let value = match v {
                            Ok(v) => {
                                json!({"mm": mm(*v), "from_base_mm": row.difference(s).map(mm)})
                            }
                            Err(e) => json!({"error": e}),
                        };
                        (name, value)
                    })
                    .collect();
                json!({"name": row.name, "tolerance_mm": mm(row.tolerance_m), "sizes": values})
            })
            .collect();
        json!({"graded": true, "groups": groups, "points_of_measure": measurements})
    }

    /// A grading change as one undo step (`name` None: showing a size, not an edit).
    fn change_grading(
        &mut self,
        template: GarmentTemplate,
        name: Option<&str>,
    ) -> Result<(), String> {
        let before = &self.project.template;
        let same = authoring::same_physics(before, &template);
        let garment = if same {
            (*self.scene.garment).clone()
        } else {
            template.compile()?
        };
        if let Some(name) = name {
            self.history.record_named(before.clone(), name);
        }
        self.install(Edit {
            reset_simulation: !same,
            template,
            garment,
            selected: None,
            new_point: None,
            dropped_archived_seams: 0,
        });
        Ok(())
    }

    fn edit_grading(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut crate::garment::grading::Grading, &GarmentTemplate) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = self.project.template.clone();
        let mut t = before.clone();
        let mut g = t
            .grading
            .take()
            .ok_or("The garment has no sizes yet: grading create first")?;
        f(&mut g, &before)?;
        g.sanitize(&before);
        g.validate()?;
        t.grading = Some(g);
        self.change_grading(t, Some(name))
    }

    fn grading(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::garment::grading::{Grading, Target};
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
        let before = serde_json::to_string(&self.project.template.grading).unwrap_or_default();
        match args.get("action").and_then(Value::as_str).unwrap_or("") {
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
                let names: Vec<&str> = sizes.iter().map(String::as_str).collect();
                let mut t = self.project.template.clone();
                t.grading = Some(Grading::new("Sizes", &names, at)?);
                self.change_grading(t, Some("Create sizes"))?;
            }
            "add_size" => {
                let g = group.as_ref().ok_or("Create sizes first")?.id.clone();
                let name = text("size")?;
                let after = match args.get("after").and_then(Value::as_str) {
                    Some(a) => Some(size_id(a)?),
                    None => None,
                };
                self.edit_grading("Add size", move |grading, _| {
                    grading.add_size(&g, &name, after.as_deref()).map(|_| ())
                })?;
            }
            "set_step" => {
                let panel = agent_ops::find_piece(&self.project.template, &text("piece")?)?
                    .id
                    .clone();
                let segment = text("segment")?;
                let step = DVec2::new(
                    number(args, "dx_mm").unwrap_or(0.),
                    number(args, "dy_mm").unwrap_or(0.),
                ) / 1000.;
                let target = Target::Point {
                    panel,
                    edge: segment,
                };
                self.edit_grading("Grade rule", move |grading, _| {
                    grading.set_step(&target, step)
                })?;
            }
            "show" => {
                let g = group.as_ref().ok_or("Create sizes first")?.id.clone();
                let size = size_id(&text("size")?)?;
                let mut t = self.project.template.clone();
                t.grading
                    .as_mut()
                    .ok_or("Create sizes first")?
                    .set_active(&g, &size)?;
                self.change_grading(t, None)?;
            }
            other => {
                return Err(format!(
                    "action '{other}': create, add_size, set_step or show"
                ));
            }
        }
        if serde_json::to_string(&self.project.template.grading).unwrap_or_default() == before {
            return Err(format!("Nothing changed: {}", self.status));
        }
        Ok(ToolResult::json(&json!({
            "done": "Sizes changed (undoable)",
            "sizes": agent_ops::describe_grading(&self.project.template),
        })))
    }

    fn points_of_measure(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::garment::grading::pom;
        let list = |template: &GarmentTemplate| {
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
        let template = self.project.template.clone();
        if template.grading.is_none() {
            return Err("The garment has no sizes yet: grading create first".into());
        }
        let tolerance = number(args, "tolerance_cm").map(|t| t / 100.);
        match action {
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
                                &template,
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
                        &template,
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
                self.edit_grading("Add measurement", move |g, _| {
                    g.add_measurement(&name, kind, tol).map(|_| ())
                })?;
            }
            "remove" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("'id' is missing")?
                    .to_owned();
                self.edit_grading("Remove measurement", move |g, _| g.remove_measurement(&id))?;
            }
            "set_tolerance" => {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("'id' is missing")?
                    .to_owned();
                let tol = tolerance.ok_or("'tolerance_cm' is missing")?;
                self.edit_grading("Measurement tolerance", move |g, _| {
                    g.measurement_mut(&id)
                        .ok_or_else(|| format!("No point of measure '{id}'"))?
                        .tolerance_m = tol;
                    Ok(())
                })?;
            }
            other => {
                return Err(format!(
                    "action '{other}': add, remove, set_tolerance or list"
                ));
            }
        }
        Ok(ToolResult::json(
            &json!({"done": "Points of measure changed (undoable)", "points_of_measure": list(&self.project.template)}),
        ))
    }

    fn measure(&mut self, args: &Value) -> Result<ToolResult, String> {
        use crate::measure3d;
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
                let present = self.avatar_present();
                let floor = if present {
                    surface
                        .vertices
                        .iter()
                        .map(|v| v.y)
                        .fold(f64::INFINITY, f64::min)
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
                let ring = present
                    .then(|| measure3d::girth(&surface.vertices, &surface.triangles, axis))
                    .flatten();
                let body = ring
                    .as_ref()
                    .map(|c| measure3d::path_length(&c.points, c.closed));
                let reach = ring
                    .as_ref()
                    .map(|c| {
                        c.points
                            .iter()
                            .map(|p| DVec2::new(p.x - axis.x, p.z - axis.z).length())
                            .fold(0f64, f64::max)
                    })
                    .map_or(0.4, |r| r * 1.6 + 0.05);
                let triangles: Vec<[usize; 3]> = self
                    .scene
                    .garment
                    .mesh
                    .triangles
                    .iter()
                    .map(|t| t.vertices)
                    .collect();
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
}

/// The comfort report in short: its worst zone and the 9 zones' peak pressures.
pub fn comfort_summary(report: &crate::body_comfort::ComfortReport) -> Value {
    let mut zones: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for (k, zone) in report.zone.iter().enumerate() {
        let p = report.pressure_pa.get(k).copied().unwrap_or(0.);
        let entry = zones
            .entry(format!("{zone:?}"))
            .or_insert((0., zone.limit_pa()));
        entry.0 = entry.0.max(p);
    }
    let worst = report.worst();
    json!({
        "worst_zone": worst.map(|h| format!("{:?}", h.zone)),
        "worst_ratio": worst.map(|h| (h.ratio * 100.).round() / 100.),
        "peak_p95_kpa": (report.peak_p95_pa() / 10.).round() / 100.,
        "contact_area_cm2": (report.contact_area_m2 * 1e4 * 10.).round() / 10.,
        "over_limit_area_cm2": (report.over_limit_area_m2 * 1e4 * 10.).round() / 10.,
        "zones": zones.into_iter().map(|(z, (peak, limit))| (z, json!({
            "peak_kpa": (peak / 10.).round() / 100.,
            "limit_kpa": (limit / 10.).round() / 100.,
        }))).collect::<serde_json::Map<_, _>>(),
    })
}

impl AppLink for HeadlessSession {
    fn call(&mut self, name: &str, arguments: &Value) -> ToolResult {
        self.call_tool(name, arguments)
    }
}
