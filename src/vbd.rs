//! CPU f64 Vertex Block Descent with OGC trust regions. Exact local gradients
//! and Hessians, positive local solve + objective-checked steps. No XPBD.
use crate::{
    avatar::SurfaceMesh,
    energy,
    garment::CompiledGarment,
    math::{Jet, Scalar},
    model::State,
    ogc::{ContactSet, OgcSettings, OgcWorld},
};
use glam::{DMat3, DVec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc, time::Instant};
pub mod audit;
mod coloring;
pub mod friction;
pub mod grab;
mod local_step;
mod prediction;
mod seam_blocks;
pub use seam_blocks::SeamBlockMetrics;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VbdSettings {
    pub dt: f64,
    pub iterations: usize,
    pub damping: f64,
    pub gravity: DVec3,
    pub contact: OgcSettings,
    /// Coulomb friction coefficient μ of every contact (cloth–avatar, cloth–cloth, floor);
    /// zero is frictionless, as before this setting existed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub friction: f64,
    /// Steady wind; none is still air (no aerodynamic force at all, as before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind: Option<Wind>,
    /// Height of a physical floor in metres (world y), or none. The floor is a fixed
    /// obstacle like the avatar: cloth rests on it within the contact shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<f64>,
    /// Most parts a step may be split into when the cloth would move further in it than
    /// its contacts let one step go (about 0.13 m/s at 1/60 s): each part is a whole step,
    /// contacts and all, of a share of the time and of the iterations (see
    /// [`VbdSettings::part`]). [`DEFAULT_MAX_SUBSTEPS`] lets free cloth fall as fast as
    /// gravity takes it; one never splits. Settings saved before this field existed split by
    /// default too.
    #[serde(
        default = "default_max_substeps",
        skip_serializing_if = "is_default_max_substeps"
    )]
    pub max_substeps: usize,
}
/// Most parts a step is split into by default: at 1/60 s with the 3 mm contact distance,
/// enough for cloth moving at about 3.4 m/s, as fast as it falls in a 60 cm drop.
pub const DEFAULT_MAX_SUBSTEPS: usize = 16;
/// The split a step gets with "Full-speed falls" off: enough for sewing and draping (cloth
/// moving up to about 0.8 m/s at 1/60 s and 3 mm), and no more work while cloth falls.
pub const CAPPED_MAX_SUBSTEPS: usize = 4;
/// Friction of the editor's new documents: a typical value for cotton on skin and on cotton.
/// [`VbdSettings::default`] keeps none, as the solvers' fixtures and probes expect.
pub const EDITOR_FRICTION: f64 = 0.3;
fn default_max_substeps() -> usize {
    DEFAULT_MAX_SUBSTEPS
}
fn is_default_max_substeps(v: &usize) -> bool {
    *v == DEFAULT_MAX_SUBSTEPS
}
/// Share of the contact query radius one step's motion may use before a split step is
/// split: the warm start keeps each vertex within 0.45 of its distance to the nearest
/// geometry, at most the query radius of four contact radii. The query of a part reaches its
/// contact radius plus its motion, so a part moving 0.3 of four radii (3.6 mm at 3 mm) has a
/// ball of about 3 mm: its warm start is barely clipped, and the cloth moves together in few
/// iterations. At 0.4 the ball fell well short of the motion; a vertex sent ahead alone was
/// pulled back by its neighbours, and a falling sheet needed many iterations per part.
const SPLIT_SHARE: f64 = 0.3;
/// Energy of one elastic or tape spring, tension only: ½·k·max(0, |x_a − x_b| − rest)².
pub(crate) fn line_energy<S: Scalar>(
    line: &crate::garment::template::CompiledLine,
    get: impl Fn(usize) -> [S; 3],
) -> S {
    let [a, b] = line.vertices;
    let d = crate::math::sub(get(a), get(b));
    let length = crate::math::dot(d, d).sqrt();
    if length.value() <= line.rest {
        return S::c(0.);
    }
    let stretch = length - S::c(line.rest);
    S::c(0.5 * line.stiffness) * stretch * stretch
}

/// Acceleration of every vertex from its panels' pressure at positions `x`: each triangle is
/// pushed with p·A along its winding normal, shared by its corners. Pinned vertices get none.
/// Evaluated at the start of each step, like wind.
fn pressure_accelerations(garment: &CompiledGarment, x: &[DVec3]) -> Vec<DVec3> {
    let mut force = vec![DVec3::ZERO; x.len()];
    for (t, p) in garment.mesh.triangles.iter().zip(&garment.pressure) {
        if *p == 0. {
            continue;
        }
        let [a, b, c] = t.vertices;
        // Half the cross product is the area times the unit normal.
        let f = (x[b] - x[a]).cross(x[c] - x[a]) * (0.5 * p);
        for i in t.vertices {
            force[i] += f / 3.;
        }
    }
    force
        .into_iter()
        .enumerate()
        .map(|(i, f)| {
            let m = garment.mesh.masses[i];
            if garment.mesh.pins[i].is_some() || m <= 0. {
                DVec3::ZERO
            } else {
                f / m
            }
        })
        .collect()
}

/// Stiffness per unit mass (1/s²) drawing a solidified panel to its fitted shape: a 10 Hz
/// spring, firm against the cloth's own sag yet soft enough to stay well conditioned.
pub const SOLIDIFY_STIFFNESS: f64 =
    (2. * std::f64::consts::PI * 10.) * (2. * std::f64::consts::PI * 10.);

/// The rotation part of `a` (Müller et al. 2016, "A robust method to extract the rotational
/// part of deformations"), refined from `q`. Unlike a polar decomposition it is well defined
/// when `a` is singular, as it is for a flat panel.
fn extract_rotation(a: glam::DMat3, mut q: glam::DQuat) -> glam::DQuat {
    for _ in 0..30 {
        let r = glam::DMat3::from_quat(q);
        let omega = r.x_axis.cross(a.x_axis) + r.y_axis.cross(a.y_axis) + r.z_axis.cross(a.z_axis);
        let denominator =
            (r.x_axis.dot(a.x_axis) + r.y_axis.dot(a.y_axis) + r.z_axis.dot(a.z_axis)).abs()
                + 1e-12;
        let w = omega / denominator;
        let angle = w.length();
        if angle < 1e-12 {
            break;
        }
        q = (glam::DQuat::from_axis_angle(w / angle, angle) * q).normalize();
    }
    q
}

/// The factor on a fabric's elastic energy in a local solve: 1 + k_d/dt with its internal
/// damping k_d (see `VbdSolver::prepare_damping`).
pub(crate) fn damped(m: &crate::model::Material, settings: &VbdSettings) -> f64 {
    1. + m.internal_damping / settings.dt
}

/// A steady, uniform wind acting on the cloth as pressure drag: each triangle of area A and
/// unit normal n, moving with velocity v, feels F = ½ ρ C_d A (r·n)|r·n| n with r = wind − v,
/// shared equally by its three corners. A thin sheet edge-on to the flow feels nothing;
/// broadside it feels the full drag. Evaluated at the start of each step (explicit), so it
/// is also the air resistance of falling cloth when the wind speed is zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wind {
    /// Wind velocity, m/s.
    pub velocity: DVec3,
    /// Drag coefficient C_d of a flat sheet broadside to the flow (about 1.2).
    pub drag: f64,
    /// Air density ρ, kg/m³.
    pub density: f64,
}

impl Default for Wind {
    fn default() -> Self {
        Self {
            // A light breeze from +Z.
            velocity: DVec3::new(0., 0., -2.),
            drag: 1.2,
            density: 1.2,
        }
    }
}

impl Wind {
    pub fn validate(&self) -> Result<(), String> {
        if !self.velocity.is_finite()
            || self.velocity.length() > 50.
            || !(0.0..=10.0).contains(&self.drag)
            || !(0.0..=10.0).contains(&self.density)
        {
            return Err("Wind needs a speed up to 50 m/s and a drag and density up to 10".into());
        }
        Ok(())
    }

    /// Acceleration of every vertex from the drag on its triangles, at positions `x` with
    /// velocities `v`. Pinned vertices get none.
    pub fn accelerations(&self, garment: &CompiledGarment, x: &[DVec3], v: &[DVec3]) -> Vec<DVec3> {
        let mut force = vec![DVec3::ZERO; x.len()];
        for t in &garment.mesh.triangles {
            let [a, b, c] = t.vertices;
            let cross = (x[b] - x[a]).cross(x[c] - x[a]);
            let double_area = cross.length();
            if double_area <= 1e-18 {
                continue;
            }
            let n = cross / double_area;
            let relative = self.velocity - (v[a] + v[b] + v[c]) / 3.;
            let normal_speed = relative.dot(n);
            let f = n
                * (0.5
                    * self.density
                    * self.drag
                    * 0.5
                    * double_area
                    * normal_speed
                    * normal_speed.abs());
            for i in t.vertices {
                force[i] += f / 3.;
            }
        }
        force
            .into_iter()
            .enumerate()
            .map(|(i, f)| {
                let m = garment.mesh.masses[i];
                if garment.mesh.pins[i].is_some() || m <= 0. {
                    DVec3::ZERO
                } else {
                    f / m
                }
            })
            .collect()
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
impl Default for VbdSettings {
    fn default() -> Self {
        Self {
            dt: 1.0 / 240.0,
            iterations: 16,
            damping: 1.5,
            gravity: DVec3::new(0.0, -9.81, 0.0),
            contact: Default::default(),
            friction: 0.0,
            wind: None,
            floor: None,
            max_substeps: DEFAULT_MAX_SUBSTEPS,
        }
    }
}
impl VbdSettings {
    pub fn validate(&self) -> Result<(), String> {
        self.contact.validate()?;
        if !self.dt.is_finite()
            || !(1e-6..=0.025).contains(&self.dt)
            || self.iterations == 0
            || self.iterations > 200
            || !self.damping.is_finite()
            || self.damping < 0.0
            || !self.gravity.is_finite()
            || self.floor.is_some_and(|h| !h.is_finite())
            || !self.friction.is_finite()
            || !(0.0..=crate::model::MAX_FRICTION).contains(&self.friction)
            || self.wind.as_ref().is_some_and(|w| w.validate().is_err())
            || !(1..=16).contains(&self.max_substeps)
        {
            return Err("Invalid VBD settings".into());
        }
        Ok(())
    }

    /// The settings of one of `parts` equal parts of a split step: a share of the time and a
    /// share of the iterations, at least [`MIN_PART_ITERATIONS`]. Many short steps with few
    /// iterations each converge better than one long step with many (Macklin et al. 2019,
    /// "Small steps in physics simulation"), and each part finds its contacts again, so
    /// cloth that is moving fast can go further for the same work.
    pub fn part(&self, parts: usize) -> VbdSettings {
        let parts = parts.max(1);
        let mut part = self.clone();
        part.dt = self.dt / parts as f64;
        part.iterations = self
            .iterations
            .div_ceil(parts)
            .max(MIN_PART_ITERATIONS)
            .min(self.iterations);
        part.max_substeps = 1;
        part
    }
}

/// Fewest local iterations a part of a split step gets.
pub const MIN_PART_ITERATIONS: usize = 4;

#[derive(Clone, Debug)]
pub struct Grab {
    pub vertices: [usize; 3],
    pub weights: [f64; 3],
    pub target: DVec3,
    pub stiffness: f64,
    /// Independent surface attachments, sorted by vertex. Empty retains the
    /// historical barycentric point grab exactly.
    pub patch: Vec<grab::PatchAttachment>,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct GpuStepProfile {
    pub coloring_ms: f64,
    pub colors: usize,
    pub packing_ms: f64,
    pub upload_ms: f64,
    pub encode_ms: f64,
    /// Submission, fence wait and mapping, including compute (not additional to it).
    pub submit_wait_ms: f64,
    /// Readback processing, precision refinement, state update and diagnostics.
    pub post_ms: f64,
    /// Scope cleanup after the internal step timer, included in full step_ms.
    pub cleanup_ms: f64,
}

/// One-shot, read-only measurement of an accepted VBD step. The sample is
/// produced after the step and never changes the accepted trajectory.
#[derive(Clone, Debug, Serialize)]
pub struct FinalDiagnostics {
    /// Physical time of the accepted state.
    pub state_time_s: f64,
    /// The accepted step duration used by the implicit-Euler residual.
    pub step_dt_s: f64,
    /// Total wall time of the sample, including detection and force audit.
    pub sample_ms: f64,
    /// Final accepted-position OGC detection time inside `sample_ms`.
    pub detection_ms: f64,
    /// Free-degree force-audit time inside `sample_ms`.
    pub residual_ms: f64,
    pub backend: FinalDiagnosticsBackend,
    pub contacts: usize,
    /// Retained nearby interactions, including currently inactive potentials.
    pub contact_terms: usize,
    /// Minimum signed feature separation when at least one retained term
    /// exists; `None` means no contact term, never a fabricated distance.
    pub minimum_distance_m: Option<f64>,
    pub free_vertices: usize,
    /// RMS over free translational degrees of freedom. `None` when every
    /// vertex is pinned; an unavailable value is never reported as zero.
    pub residual_rms_n: Option<f64>,
    pub residual_kind: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalDiagnosticsBackend {
    /// The accepted step and the final-state audit both used the CPU solver.
    Cpu,
    /// The accepted state came from the GPU backend; the audit itself is the
    /// CPU force path, so no GPU timing or GPU residual is claimed.
    CpuAuditOfGpuState,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct VbdMetrics {
    pub seam_blocks: SeamBlockMetrics,
    pub motion: Option<crate::motion::MotionMetrics>,
    pub time_s: f64,
    pub dt_s: f64,
    pub step_ms: f64,
    pub detection_ms: f64,
    pub contact_profile: crate::ogc::DetectionProfile,
    pub solve_ms: f64,
    /// Hardware timestamps; absent for CPU or unsupported timestamp queries.
    pub gpu_compute_ms: Option<f64>,
    pub gpu_profile: Option<GpuStepProfile>,
    /// Native 32-lane subgroup reduction; portable workgroup fallback otherwise.
    pub gpu_subgroups: bool,
    /// Vertices advanced in f64 for roundoff or sparse directional restrictions.
    pub precision_vertices: usize,
    pub precision_ms: f64,
    pub directional_vertices: usize,
    pub iterations: usize,
    pub contacts: usize,
    /// Retained nearby interactions, including currently inactive potentials.
    pub contact_terms: usize,
    pub detection_updates: usize,
    pub broad_phase_rebuilds: usize,
    pub truncated_vertices: usize,
    pub minimum_distance_m: f64,
    pub max_seam_gap_m: f64,
    pub extension_p95_percent: f64,
    pub extension_max_percent: f64,
    pub residual_rms_n: Option<f64>,
}
#[derive(Clone)]
struct Stitch {
    terms: Vec<(usize, f64)>,
    stiffness: f64,
}
#[derive(Clone)]
pub struct VbdSolver {
    /// Optional CPU diagnostic: energy changes at identical geometry when the
    /// contact set refreshes inside the most recent step. Disabled by default.
    pub contact_refresh_audit: Option<Vec<f64>>,
    /// Highest signed refresh delta in the latest CPU step, when audit is on.
    /// Capture only; never read by the numerical algorithm.
    pub contact_refresh_capture: Option<crate::ogc::diagnostics::RefreshEvent>,
    local_probe: local_step::LocalSolveProbe,
    pub(crate) seam_block_sweeps: usize,
    seam_components: Vec<seam_blocks::Block>,
    pub(crate) motion: crate::motion::MotionMonitor,
    pub(crate) prediction: prediction::Prediction,
    pub garment: Arc<CompiledGarment>,
    pub world: OgcWorld,
    triangles: Vec<Vec<usize>>,
    hinges: Vec<Vec<usize>>,
    stitches: Vec<Stitch>,
    vertex_stitches: Vec<Vec<usize>>,
    /// Elastic and tape springs touching each vertex (indices into `garment.lines`).
    pub(crate) vertex_lines: Vec<Vec<usize>>,
    graph: Vec<Vec<usize>>,
    /// Friction of the current contact set, frozen at its detection; matched to a contact by
    /// index and checked by kind and vertices, so another contact set never picks it up.
    pub(crate) friction: Vec<Option<friction::FrictionTerm>>,
    /// Accelerations besides gravity for the current step (wind), per vertex; empty if none.
    pub(crate) external: Vec<DVec3>,
    /// The constant part of internal damping for the current step, as an acceleration per
    /// vertex (see `prepare_damping`); empty if no fabric is damped.
    damping_shift: Vec<DVec3>,
    /// This step's solidify target of each vertex (none outside solidified panels), and the
    /// last fitted rotation of each solidified panel, to start the next fit from.
    solid_target: Vec<Option<DVec3>>,
    solid_rotation: Vec<glam::DQuat>,
    /// Collision distance of each vertex's fabric, the largest of its triangles'; none where
    /// the scene's applies. Empty when no fabric sets its own.
    collision: Vec<Option<f64>>,
    /// Each moving vertex's own friction coefficient, from its fabric; empty when no fabric
    /// sets one, so every contact takes the scene's.
    fabric_friction: Vec<Option<f64>>,
}
/// Shared atomic rollback snapshot for both CPU [`VbdSolver::step`] and GPU [`crate::gpu_vbd::GpuVbd::step`].
///
/// Captures all solver-internal state that can be mutated before or during a substep so any `Err`
/// restores `state` and `solver` bit-for-bit. When `capture_commit_state` is `false` (unsplit
/// `parts <= 1` steps), `state`, `prediction`, and `motion` are not cloned because single-part
/// steps only mutate them in their infallible final commit block.
pub(crate) struct StepRollback {
    state: Option<State>,
    prediction: Option<prediction::Prediction>,
    motion: Option<crate::motion::MotionMonitor>,
    world: crate::ogc::OgcWorldSnapshot,
    solid_rotation: Vec<glam::DQuat>,
    solid_target: Vec<Option<DVec3>>,
    external: Vec<DVec3>,
    damping_shift: Vec<DVec3>,
    friction: Vec<Option<friction::FrictionTerm>>,
    contact_refresh_audit: Option<Vec<f64>>,
    contact_refresh_capture: Option<crate::ogc::diagnostics::RefreshEvent>,
}

impl StepRollback {
    pub(crate) fn capture(
        solver: &mut VbdSolver,
        state: &State,
        capture_commit_state: bool,
    ) -> Self {
        let contact_refresh_audit = solver.contact_refresh_audit.as_mut().map(std::mem::take);
        Self {
            state: capture_commit_state.then(|| state.clone()),
            prediction: capture_commit_state.then(|| solver.prediction.clone()),
            motion: capture_commit_state.then(|| solver.motion.clone()),
            world: solver.world.snapshot(),
            solid_rotation: solver.solid_rotation.clone(),
            solid_target: std::mem::take(&mut solver.solid_target),
            external: std::mem::take(&mut solver.external),
            damping_shift: std::mem::take(&mut solver.damping_shift),
            friction: std::mem::take(&mut solver.friction),
            contact_refresh_audit,
            contact_refresh_capture: std::mem::take(&mut solver.contact_refresh_capture),
        }
    }

    pub(crate) fn restore(self, solver: &mut VbdSolver, state: &mut State) {
        if let Some(saved) = self.state {
            *state = saved;
        }
        if let Some(prediction) = self.prediction {
            solver.prediction = prediction;
        }
        if let Some(motion) = self.motion {
            solver.motion = motion;
        }
        solver.world.restore(self.world);
        solver.solid_rotation = self.solid_rotation;
        solver.solid_target = self.solid_target;
        solver.external = self.external;
        solver.damping_shift = self.damping_shift;
        solver.friction = self.friction;
        if let Some(audit) = self.contact_refresh_audit {
            solver.contact_refresh_audit = Some(audit);
        }
        solver.contact_refresh_capture = self.contact_refresh_capture;
    }
}

impl VbdSolver {
    /// Move the obstacle (the avatar, with the floor when it has one) to `obstacle`, the same
    /// mesh in a new position, while the cloth is at `x`. Small moves are pushed through the
    /// contact barrier like any other motion of the cloth relative to the body.
    pub fn set_obstacle(&mut self, x: &[DVec3], obstacle: &SurfaceMesh) -> Result<(), String> {
        obstacle.validate()?;
        self.world.set_fixed(x, &obstacle.vertices)
    }

    /// Go on with `garment`, the same mesh as the solver's with other rest shapes, seam
    /// stiffnesses, or pressure (a fabric key's or a seam stiffness ramp's): verifies mesh and
    /// seam/sample topology match, refreshes `self.stitches` so vertex sweeps,
    /// [`Self::audit_energy`], and `seam_blocks` remain on the same implicit objective, and
    /// swaps `self.garment` from the next step on.
    pub fn set_garment(&mut self, garment: Arc<CompiledGarment>) -> Result<(), String> {
        let (a, b) = (&self.garment.mesh, &garment.mesh);
        if a.uv.len() != b.uv.len()
            || a.triangles.len() != b.triangles.len()
            || a.triangles
                .iter()
                .zip(&b.triangles)
                .any(|(s, t)| s.vertices != t.vertices)
        {
            return Err("The new garment is another mesh".into());
        }
        let (sa, sb) = (&self.garment.seams, &garment.seams);
        let sample_count: usize = sb.iter().map(|s| s.samples.len()).sum();
        if sample_count != self.stitches.len()
            || sa.len() != sb.len()
            || sa.iter().zip(sb).any(|(u, v)| {
                u.samples.len() != v.samples.len()
                    || u.samples
                        .iter()
                        .zip(&v.samples)
                        .any(|(p, q)| p.point.terms.len() != q.point.terms.len())
            })
        {
            return Err("The new garment has different seams".into());
        }
        let mut idx = 0usize;
        for seam in sb {
            for sample in &seam.samples {
                self.stitches[idx].stiffness = seam.stiffness * sample.weight_m;
                idx += 1;
            }
        }
        self.garment = garment;
        Ok(())
    }

    pub fn new(
        garment: Arc<CompiledGarment>,
        avatar: Option<&SurfaceMesh>,
        state: &State,
    ) -> Result<Self, String> {
        let n = garment.mesh.uv.len();
        if state.x.len() != n || state.v.len() != n {
            return Err("VBD state dimensions do not match garment".into());
        }
        if garment
            .mesh
            .pins
            .iter()
            .enumerate()
            .any(|(i, p)| p.is_some_and(|p| state.x[i].distance(p) > 1e-10))
        {
            return Err(
                "VBD pinned positions must match their constraints before initialization".into(),
            );
        }
        let mut x = state.x.clone();
        let mut faces: Vec<_> = garment.mesh.triangles.iter().map(|t| t.vertices).collect();
        if let Some(a) = avatar {
            a.validate()?;
            x.extend_from_slice(&a.vertices);
            faces.extend(a.triangles.iter().map(|t| t.map(|i| i + n)));
        }
        let mut stitches = Vec::new();
        for seam in &garment.seams {
            for sample in &seam.samples {
                stitches.push(Stitch {
                    terms: sample.point.terms.clone(),
                    stiffness: seam.stiffness * sample.weight_m,
                });
            }
        }
        let excluded: BTreeSet<[usize; 2]> = garment.contact_exclusions().collect();
        let mut world = OgcWorld::new(&x, faces, n, excluded)?;
        world.set_inert(garment.inert.clone())?;
        world.validate_start(&x)?;
        world.directional_bounds = true;
        let mut triangles = vec![vec![]; n];
        let mut hinges = vec![vec![]; n];
        let mut vertex_stitches = vec![vec![]; n];
        let mut vertex_lines = vec![vec![]; n];
        let mut graph = vec![BTreeSet::new(); n];
        let mut connect = |ids: &[usize]| {
            for a in ids {
                for b in ids {
                    if a != b {
                        graph[*a].insert(*b);
                    }
                }
            }
        };
        for (i, t) in garment.mesh.triangles.iter().enumerate() {
            for v in t.vertices {
                triangles[v].push(i);
            }
            connect(&t.vertices);
        }
        for (i, h) in garment.mesh.hinges.iter().enumerate() {
            for v in h.vertices {
                hinges[v].push(i);
            }
            connect(&h.vertices);
        }
        for (i, s) in stitches.iter().enumerate() {
            let ids: Vec<_> = s.terms.iter().map(|(v, _)| *v).collect();
            for v in &ids {
                vertex_stitches[*v].push(i);
            }
            connect(&ids);
        }
        for (i, line) in garment.lines.iter().enumerate() {
            for v in line.vertices {
                vertex_lines[v].push(i);
            }
            connect(&line.vertices);
        }
        let mut solver = Self {
            contact_refresh_audit: None,
            contact_refresh_capture: None,
            local_probe: Default::default(),
            seam_block_sweeps: 0,
            seam_components: Vec::new(),
            motion: Default::default(),
            prediction: Default::default(),
            garment,
            world,
            triangles,
            hinges,
            stitches,
            vertex_stitches,
            vertex_lines,
            graph: graph
                .into_iter()
                .map(|neighbors| neighbors.into_iter().collect())
                .collect(),
            friction: vec![],
            external: vec![],
            damping_shift: vec![],
            solid_target: vec![],
            solid_rotation: vec![],
            collision: vec![],
            fabric_friction: vec![],
        };
        let mut collision = vec![None; n];
        let mut fabric_friction = vec![None; n];
        for t in &solver.garment.mesh.triangles {
            let m = &solver.garment.materials[t.material];
            for v in t.vertices {
                if let Some(d) = m.collision_distance {
                    collision[v] = Some(collision[v].map_or(d, |c: f64| c.max(d)));
                }
                if let Some(mu) = m.friction {
                    fabric_friction[v] = Some(fabric_friction[v].map_or(mu, |f: f64| f.max(mu)));
                }
            }
        }
        if collision.iter().any(Option::is_some) {
            solver.collision = collision;
        }
        if fabric_friction.iter().any(Option::is_some) {
            solver.fabric_friction = fabric_friction;
        }
        Ok(solver)
    }
    /// Friction data for `contacts` from the positions `start` at the start of the step, with
    /// each fabric's own coefficient where it sets one.
    pub(crate) fn friction_terms(
        &self,
        contacts: &ContactSet,
        start: &[DVec3],
        settings: &VbdSettings,
    ) -> Vec<Option<friction::FrictionTerm>> {
        friction::fabric_friction_terms(contacts, start, start, settings, &self.fabric_friction)
    }
    /// Whether vertex `v` gives no way to contact `c`: it sits on the lower-layer side of a
    /// contact between pieces of different simulation layers. That side keeps no energy of
    /// the contact, so the outer piece alone moves; the conservative bounds still keep both
    /// apart. Contacts with the avatar or the floor, and layer-0 garments, are unaffected.
    pub(crate) fn yields(&self, c: &crate::ogc::potential::Contact, v: usize) -> bool {
        let layers = &self.garment.layers;
        if layers.is_empty() {
            return false;
        }
        use crate::ogc::potential::Kind;
        let first = match c.kind {
            Kind::EdgeEdge | Kind::EdgeEdgeInterior | Kind::SegmentSegment => 2,
            _ => 1,
        };
        let side = |vertices: &[usize]| {
            vertices
                .iter()
                .filter_map(|u| layers.get(*u))
                .max()
                .copied()
        };
        let (a, b) = (&c.vertices[..first], &c.vertices[first..c.count]);
        let (Some(la), Some(lb)) = (side(a), side(b)) else {
            return false;
        };
        let mine = if a.contains(&v) { la } else { lb };
        mine < la.max(lb)
    }
    /// Hand the contact detection each vertex's collision distance for these settings, and
    /// return the largest contact radius.
    pub(crate) fn prepare_collision(&mut self, settings: &VbdSettings) -> Result<f64, String> {
        let r = settings.contact.radius;
        self.world
            .set_cloth_radius(self.collision.iter().map(|d| d.unwrap_or(r)).collect())?;
        Ok(self.world.max_radius(r))
    }
    /// Gravity plus this step's external acceleration of vertex `v`.
    pub(crate) fn acceleration(&self, settings: &VbdSettings, v: usize) -> DVec3 {
        settings.gravity
            + self.external.get(v).copied().unwrap_or(DVec3::ZERO)
            + self.damping_shift.get(v).copied().unwrap_or(DVec3::ZERO)
    }
    /// Set this step's external accelerations (wind) and internal damping from the settings at
    /// the given state.
    pub(crate) fn prepare_external(&mut self, settings: &VbdSettings, state: &State) {
        self.external = match &settings.wind {
            Some(wind) => wind.accelerations(&self.garment, &state.x, &state.v),
            None => vec![],
        };
        if !self.garment.pressure.is_empty() {
            let push = pressure_accelerations(&self.garment, &state.x);
            if self.external.is_empty() {
                self.external = push;
            } else {
                for (a, p) in self.external.iter_mut().zip(push) {
                    *a += p;
                }
            }
        }
        self.prepare_damping(settings, state);
        self.prepare_solid(settings, state);
    }
    /// The inertia term of vertex `v` this step, as a target position and a weight (N/m): the
    /// implicit-Euler prediction with mass m·damp/dt², joined by a solidified panel's spring
    /// of stiffness m·ω² to its solidify target. Both are quadratic, so their sum is one.
    pub(crate) fn inertia_target(
        &self,
        settings: &VbdSettings,
        state: &State,
        v: usize,
    ) -> (DVec3, f64) {
        let dt = settings.dt;
        let damp = 1. + settings.damping * dt;
        let target =
            state.x[v] + (state.v[v] * dt + self.acceleration(settings, v) * dt * dt) / damp;
        let inertia = self.garment.mesh.masses[v] * damp / (dt * dt);
        match self.solid_target.get(v).copied().flatten() {
            Some(s) => {
                let k = self.garment.mesh.masses[v] * SOLIDIFY_STIFFNESS;
                ((target * inertia + s * k) / (inertia + k), inertia + k)
            }
            None => (target, inertia),
        }
    }
    /// Fit each solidified panel's captured shape, rotated and moved, to where its vertices
    /// are heading this step (their inertia targets), and draw them toward the fit. A rigid
    /// motion of the panel is followed exactly; only changes of shape are resisted.
    fn prepare_solid(&mut self, settings: &VbdSettings, state: &State) {
        self.solid_target.clear();
        if self.garment.solid.is_empty() {
            return;
        }
        self.solid_rotation
            .resize(self.garment.solid.len(), glam::DQuat::IDENTITY);
        let mut targets = vec![None; state.x.len()];
        let dt = settings.dt;
        let damp = 1. + settings.damping * dt;
        for (k, group) in self.garment.solid.iter().enumerate() {
            let heading: Vec<DVec3> = group
                .vertices
                .iter()
                .map(|&v| {
                    state.x[v] + (state.v[v] * dt + self.acceleration(settings, v) * dt * dt) / damp
                })
                .collect();
            let count = heading.len().max(1) as f64;
            let centre = heading.iter().sum::<DVec3>() / count;
            let rest = group.reference.iter().sum::<DVec3>() / count;
            let mut a = glam::DMat3::ZERO;
            for (p, r) in heading.iter().zip(&group.reference) {
                let (p, r) = (*p - centre, *r - rest);
                a += glam::DMat3::from_cols(p * r.x, p * r.y, p * r.z);
            }
            let q = extract_rotation(a, self.solid_rotation[k]);
            self.solid_rotation[k] = q;
            for (&v, r) in group.vertices.iter().zip(&group.reference) {
                if self.garment.mesh.pins[v].is_none() {
                    targets[v] = Some(centre + q * (*r - rest));
                }
            }
        }
        self.solid_target = targets;
    }
    /// Internal damping adds the force −(k_d/dt)(∇E(x) − ∇E(xᵗ)) on each vertex, with E a
    /// damped fabric's membrane and bending energy and xᵗ the start of the step: it resists
    /// stretching and bending motion, and none for a rigid motion, which leaves ∇E unchanged.
    /// In the local solves that is the elastic energy scaled by 1 + k_d/dt (see `damped`)
    /// plus the constant (k_d/dt)∇E(xᵗ)·x per vertex, which this folds into the inertia
    /// target as an acceleration ∇E(xᵗ)·k_d/dt / m.
    fn prepare_damping(&mut self, settings: &VbdSettings, state: &State) {
        self.damping_shift.clear();
        if self
            .garment
            .materials
            .iter()
            .all(|m| m.internal_damping == 0.)
        {
            return;
        }
        let shift = (0..state.x.len())
            .map(|v| {
                if self.garment.mesh.pins[v].is_some() {
                    return DVec3::ZERO;
                }
                let get = |i: usize| {
                    if i == v {
                        std::array::from_fn(|k| Jet::<3>::variable(state.x[v][k], k))
                    } else {
                        state.x[i].to_array().map(Jet::c)
                    }
                };
                let mut gradient = Jet::<3>::c(0.);
                for i in &self.triangles[v] {
                    let t = &self.garment.mesh.triangles[*i];
                    let m = &self.garment.materials[t.material];
                    if m.internal_damping > 0. {
                        gradient = gradient
                            + energy::membrane(t.vertices.map(get), t, m)
                                * Jet::c(m.internal_damping / settings.dt);
                    }
                }
                for i in &self.hinges[v] {
                    let h = &self.garment.mesh.hinges[*i];
                    let m = &self.garment.materials[h.material];
                    if m.internal_damping > 0. {
                        gradient = gradient
                            + energy::bending(h.vertices.map(get), h, m)
                                * Jet::c(m.internal_damping / settings.dt);
                    }
                }
                DVec3::from_array(gradient.g) / self.garment.mesh.masses[v]
            })
            .collect();
        self.damping_shift = shift;
    }
    pub(crate) fn colors(&self, contact: &ContactSet, grab: Option<&Grab>) -> Vec<Vec<usize>> {
        coloring::colors(&self.graph, contact, grab)
    }
    pub(crate) fn local<S: Scalar>(
        &self,
        v: usize,
        p: [S; 3],
        x: &[DVec3],
        contact: &ContactSet,
        settings: &VbdSettings,
        grab: Option<&Grab>,
    ) -> S {
        let get = |i: usize| if i == v { p } else { x[i].to_array().map(S::c) };
        let mut value = S::c(0.0);
        for i in &self.triangles[v] {
            let t = &self.garment.mesh.triangles[*i];
            let m = &self.garment.materials[t.material];
            value = value + energy::membrane(t.vertices.map(get), t, m) * S::c(damped(m, settings));
        }
        for i in &self.hinges[v] {
            let h = &self.garment.mesh.hinges[*i];
            let m = &self.garment.materials[h.material];
            value = value + energy::bending(h.vertices.map(get), h, m) * S::c(damped(m, settings));
        }
        for i in &self.vertex_lines[v] {
            value = value + line_energy(&self.garment.lines[*i], get);
        }
        for i in &self.vertex_stitches[v] {
            let s = &self.stitches[*i];
            let mut d = [S::c(0.0); 3];
            for (j, w) in &s.terms {
                let q = get(*j);
                for k in 0..3 {
                    d[k] = d[k] + S::c(*w) * q[k];
                }
            }
            value = value + S::c(0.5 * s.stiffness) * crate::math::dot(d, d);
        }
        for i in &contact.incident[v] {
            let c = &contact.contacts[*i];
            if self.yields(c, v) {
                continue;
            }
            value = value
                + c.energy(
                    c.vertices.map(get),
                    contact.radius(*i, settings.contact.radius),
                    settings.contact.stiffness,
                );
            if let Some(f) = self
                .friction
                .get(*i)
                .and_then(Option::as_ref)
                .filter(|f| f.kind == c.kind && f.vertices == c.vertices)
            {
                value = value + f.energy(get);
            }
        }
        if let Some(g) = grab.filter(|g| g.vertices.contains(&v)) {
            let mut d = g.target.to_array().map(|a| S::c(-a));
            for (j, w) in g.vertices.iter().zip(g.weights) {
                let q = get(*j);
                for k in 0..3 {
                    d[k] = d[k] + S::c(w) * q[k];
                }
            }
            value = value + S::c(0.5 * g.point_stiffness()) * crate::math::dot(d, d);
        }
        if let Some(g) = grab
            && let Some(a) = g.attachment(v)
        {
            let target = g.target + a.offset;
            let d = crate::math::sub(get(v), target.to_array().map(S::c));
            value = value + S::c(0.5 * g.patch_stiffness() * a.weight) * crate::math::dot(d, d);
        }
        value
    }
    /// Format a degenerate-face rejection naming the piece, 2D rest centroid in cm, and plain
    /// recovery actions while preserving the `"OGC degenerate face"` substring.
    fn degenerate_face_error(&self, triangle_index: usize) -> String {
        let piece = self
            .garment
            .panels
            .iter()
            .find(|p| p.triangles.contains(&triangle_index))
            .map_or("garment", |p| p.id.as_str());
        let tri = &self.garment.mesh.triangles[triangle_index];
        let uv = (self.garment.mesh.uv[tri.vertices[0]]
            + self.garment.mesh.uv[tri.vertices[1]]
            + self.garment.mesh.uv[tri.vertices[2]])
            / 3.0;
        let clean_cm = |m: f64| {
            let cm = m * 100.0;
            if cm.abs() < 0.05 { 0.0 } else { cm }
        };
        format!(
            "OGC degenerate face on {piece} at ({:.1}, {:.1}) cm; step rejected — undo or reset the arrangement",
            clean_cm(uv.x),
            clean_cm(uv.y),
        )
    }

    /// Pre-commit finiteness and face-area check shared by CPU (`VbdSolver::step_once`) and GPU
    /// (`GpuVbd::step_inner`).
    ///
    /// Runs before any mutation of `state` (`x`, `v`, `time`): verifies `new_x`, derived
    /// velocities `(new_x - state.x) / dt`, and `state.time + dt` are finite, and verifies every
    /// triangle satisfies `|(x1 - x0) × (x2 - x0)|² > 1e-24`.
    pub(crate) fn validate_pre_commit(
        &self,
        state: &State,
        new_x: &[DVec3],
        dt: f64,
    ) -> Result<(), String> {
        let n = self.garment.mesh.uv.len();
        if new_x.len() < n || !(state.time + dt).is_finite() {
            return Err("Non-finite VBD result; state unchanged".into());
        }
        for (i, &position) in new_x.iter().take(n).enumerate() {
            let velocity = (position - state.x[i]) / dt;
            if !position.is_finite() || !velocity.is_finite() {
                return Err("Non-finite VBD result; state unchanged".into());
            }
        }
        for (ti, tri) in self.garment.mesh.triangles.iter().enumerate() {
            let [a, b, c] = tri.vertices.map(|i| new_x[i]);
            let cross_sq = (b - a).cross(c - a).length_squared();
            if cross_sq.is_nan() || cross_sq <= crate::ogc::MIN_INITIAL_FACE_CROSS_SQ {
                return Err(self.degenerate_face_error(ti));
            }
        }
        Ok(())
    }

    /// State is committed only after a finite step. Fixed geometry never moves.
    pub fn step(
        &mut self,
        state: &mut State,
        settings: &VbdSettings,
        grab: Option<&Grab>,
    ) -> Result<VbdMetrics, String> {
        settings.validate()?;
        let parts = self.parts(state, settings);
        let rollback = StepRollback::capture(self, state, parts > 1);
        let result = if parts <= 1 {
            self.step_once(state, settings, grab)
        } else {
            let part = settings.part(parts);
            let mut total: Option<VbdMetrics> = None;
            let mut failed = None;
            for _ in 0..parts {
                match self.step_once(state, &part, grab) {
                    Ok(m) => {
                        total = Some(match total {
                            None => m,
                            Some(mut t) => {
                                t.step_ms += m.step_ms;
                                t.detection_ms += m.detection_ms;
                                t.solve_ms += m.solve_ms;
                                t.detection_updates += m.detection_updates;
                                t.broad_phase_rebuilds += m.broad_phase_rebuilds;
                                VbdMetrics {
                                    step_ms: t.step_ms,
                                    detection_ms: t.detection_ms,
                                    solve_ms: t.solve_ms,
                                    detection_updates: t.detection_updates,
                                    broad_phase_rebuilds: t.broad_phase_rebuilds,
                                    ..m
                                }
                            }
                        });
                    }
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            match failed {
                Some(e) => Err(e),
                None => {
                    let mut total = total.expect("at least two parts");
                    total.dt_s = settings.dt;
                    Ok(total)
                }
            }
        };
        if result.is_err() {
            rollback.restore(self, state);
        }
        result
    }

    /// How many parts a step of `settings` is split into: enough that no free vertex's
    /// motion (its velocity and gravity over the step) exceeds what one step's contacts
    /// allow, up to `max_substeps`.
    pub fn parts(&self, state: &State, settings: &VbdSettings) -> usize {
        if settings.max_substeps <= 1 {
            return 1;
        }
        let dt = settings.dt;
        let fall = 0.5 * settings.gravity.length() * dt * dt;
        let motion = state
            .v
            .iter()
            .enumerate()
            .filter(|(i, _)| self.garment.mesh.pins[*i].is_none())
            .map(|(_, v)| v.length() * dt + fall)
            .fold(0., f64::max);
        let allowed = SPLIT_SHARE * 4. * settings.contact.radius;
        ((motion / allowed).ceil() as usize).clamp(1, settings.max_substeps)
    }

    fn step_once(
        &mut self,
        state: &mut State,
        settings: &VbdSettings,
        grab: Option<&Grab>,
    ) -> Result<VbdMetrics, String> {
        let n = self.garment.mesh.uv.len();
        if state.x.len() != n
            || state.v.len() != n
            || !state.time.is_finite()
            || state.x.iter().chain(&state.v).any(|v| !v.is_finite())
        {
            return Err("Invalid VBD state".into());
        }
        if let Some(g) = grab
            && (g.vertices.iter().any(|i| *i >= n)
                || !g.target.is_finite()
                || !g.stiffness.is_finite()
                || g.stiffness <= 0.0
                || g.weights.iter().any(|w| !w.is_finite() || *w < 0.0)
                || (g.weights.iter().sum::<f64>() - 1.0).abs() > 1e-8
                || !g.valid_patch(n))
        {
            return Err("Invalid mouse attachment".into());
        }
        let start = Instant::now();
        let mut metrics = VbdMetrics {
            dt_s: settings.dt,
            iterations: settings.iterations,
            ..Default::default()
        };
        let dt = settings.dt;
        let old_velocity = state.v.clone();
        self.prepare_external(settings, state);
        let guess = self.prediction.guess(state, settings, &self.external);
        let (target, inertia): (Vec<_>, Vec<_>) = (0..n)
            .map(|i| self.inertia_target(settings, state, i))
            .unzip();
        let predicted_motion = target
            .iter()
            .zip(&state.x)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0, f64::max);
        let radius = self.prepare_collision(settings)?;
        let rq = (radius + predicted_motion).clamp(2.0 * radius, 4.0 * radius);
        let mut x = self.world.positions(&state.x);
        let start_positions = x.clone();
        self.contact_refresh_capture = None;
        if let Some(audit) = &mut self.contact_refresh_audit {
            audit.clear();
        }
        let detect = Instant::now();
        let mut contacts = self.world.detect(&x, rq, &settings.contact)?;
        if contacts.minimum_distance <= 1e-12 {
            return Err("OGC zero separation; step rejected, reset the arrangement".into());
        }
        self.friction = self.friction_terms(&contacts, &start_positions, settings);
        metrics.detection_ms += detect.elapsed().as_secs_f64() * 1000.0;
        metrics.detection_updates += 1;
        metrics.broad_phase_rebuilds += usize::from(contacts.broad_phase_rebuilt);
        metrics.contact_profile += contacts.profile;
        let mut colors = self.colors(&contacts, grab);
        // Conservative warm start; no unbounded inertial prediction crosses a face.
        let mut clipped = 0;
        for i in 0..n {
            if self.garment.mesh.pins[i].is_none() {
                let (p, b) = contacts.truncate(i, guess[i]);
                x[i] = p;
                clipped += usize::from(b);
            }
        }
        for sweep in 0..settings.iterations {
            if clipped > 0 && clipped as f64 >= settings.contact.refresh_fraction * n as f64 {
                let detect = Instant::now();
                let previous_energy = self
                    .contact_refresh_audit
                    .as_ref()
                    .map(|_| contacts.value(&x, &settings.contact));
                let refreshed = self.world.detect(&x, rq, &settings.contact)?;
                if let (Some(audit), Some(previous)) =
                    (&mut self.contact_refresh_audit, previous_energy)
                {
                    let delta = refreshed.value(&x, &settings.contact) - previous;
                    audit.push(delta);
                    if self
                        .contact_refresh_capture
                        .as_ref()
                        .is_none_or(|e| delta > e.delta_j)
                    {
                        self.contact_refresh_capture =
                            Some(crate::ogc::diagnostics::refresh_event(
                                &contacts,
                                &refreshed,
                                &x,
                                n,
                                &settings.contact,
                                sweep + 1,
                                delta,
                            ));
                    }
                }
                contacts = refreshed;
                // Normal forces stay lagged to the start of the step: an intermediate iterate
                // pressed into the barrier would overstate them.
                self.friction = self.friction_terms(&contacts, &start_positions, settings);
                colors = self.colors(&contacts, grab);
                metrics.detection_ms += detect.elapsed().as_secs_f64() * 1000.0;
                metrics.detection_updates += 1;
                metrics.broad_phase_rebuilds += usize::from(contacts.broad_phase_rebuilt);
                metrics.contact_profile += contacts.profile;
            }
            clipped = 0;
            let mut residual = 0.0;
            for color in &colors {
                let updates: Vec<_> = color
                    .par_iter()
                    .map(|&v| -> Result<_, String> {
                        if self.garment.mesh.pins[v].is_some() {
                            return Ok((v, x[v], false, 0.0));
                        }
                        let (accepted, truncated, residual) = self.local_step(
                            v,
                            &x,
                            &contacts,
                            settings,
                            grab,
                            (target[v], inertia[v]),
                        )?;
                        Ok((v, accepted, truncated, residual))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                for (v, p, c, r) in updates {
                    x[v] = p;
                    clipped += usize::from(c);
                    residual += r;
                }
            }
            metrics.truncated_vertices += clipped;
            metrics.residual_rms_n = Some((residual / (3 * n) as f64).sqrt());
        }
        metrics.seam_blocks = self.refine_seams(&mut x, state, &contacts, settings, grab);
        if x.iter().any(|v| !v.is_finite()) {
            return Err("Non-finite VBD result; state unchanged".into());
        }
        // Final bound feasibility is an invariant, not a post-Newton correction.
        if (0..n).any(|i| !contacts.contains(i, x[i], 1e-10)) {
            return Err("OGC trust-region invariant failed".into());
        }
        self.validate_pre_commit(state, &x, dt)?;
        for (i, position) in x.iter().take(n).enumerate() {
            state.v[i] = (*position - state.x[i]) / dt;
            state.x[i] = *position;
        }
        state.time += dt;
        self.prediction.record(&old_velocity, state, settings);
        metrics.motion = Some(self.motion.record(&old_velocity, state, dt, &self.garment));
        metrics.time_s = state.time;
        metrics.contacts = contacts.active_contacts;
        metrics.contact_terms = contacts.contacts.len();
        metrics.minimum_distance_m = contacts.minimum_distance;
        metrics.directional_vertices = contacts.directional.vertex_count();
        metrics.max_seam_gap_m = self.garment.max_seam_gap(&state.x);
        [metrics.extension_p95_percent, metrics.extension_max_percent] =
            crate::garment::diagnostics::extension_percent(&self.garment, state);
        metrics.step_ms = start.elapsed().as_secs_f64() * 1000.0;
        metrics.solve_ms = metrics.step_ms - metrics.detection_ms;
        Ok(metrics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_pre_commit_rejects_velocity_and_time_overflow_from_finite_positions() {
        let g = Arc::new(
            crate::garment::GarmentTemplate::two_panel_demo()
                .compile()
                .unwrap(),
        );
        let state = g.initial_state.clone();
        let solver = VbdSolver::new(g, None, &state).unwrap();

        // Finite `new_x` and finite `state.x` whose derived velocity `(new_x - state.x) / dt`
        // overflows `f64::MAX`.
        let mut far_x = state.x.clone();
        far_x[0] = DVec3::new(1.0e304, 0.0, 0.0);
        assert!(
            solver.validate_pre_commit(&state, &far_x, 1.0e-6).is_err(),
            "derived velocity overflow from finite positions must be rejected before commit"
        );

        // Finite `state.time` whose `state.time + dt` overflows `f64::MAX`.
        let mut late_state = state.clone();
        late_state.time = f64::MAX;
        assert!(
            solver
                .validate_pre_commit(&late_state, &state.x, 1.0e308)
                .is_err(),
            "time + dt overflow must be rejected before commit"
        );
    }

    #[test]
    fn set_garment_synchronizes_stitch_stiffnesses_and_step_result() {
        let t = crate::garment::GarmentTemplate::two_panel_demo();
        let full = Arc::new(t.compile().unwrap());
        let base: Vec<f64> = full.seams.iter().map(|s| s.stiffness).collect();
        let scaled = Arc::new(crate::garment::sdf_arrange::scale_garment_seams(
            &full, &base, 0.25,
        ));
        let mut state_ramped = full.initial_state.clone();
        let mut state_fresh = full.initial_state.clone();
        let mut solver_ramped = VbdSolver::new(scaled, None, &state_ramped).unwrap();
        let mut solver_fresh = VbdSolver::new(full.clone(), None, &state_fresh).unwrap();
        assert!(!solver_fresh.stitches.is_empty());
        for (r, f) in solver_ramped.stitches.iter().zip(&solver_fresh.stitches) {
            assert!((r.stiffness - f.stiffness * 0.25).abs() <= 1e-9);
        }

        solver_ramped.set_garment(full.clone()).unwrap();
        for (r, f) in solver_ramped.stitches.iter().zip(&solver_fresh.stitches) {
            assert!((r.stiffness - f.stiffness).abs() <= 1e-12);
        }

        let settings = VbdSettings::default();
        solver_ramped
            .step(&mut state_ramped, &settings, None)
            .unwrap();
        solver_fresh
            .step(&mut state_fresh, &settings, None)
            .unwrap();
        for (a, b) in state_ramped.x.iter().zip(&state_fresh.x) {
            assert!(a.distance(*b) <= 1e-12);
        }

        let mut no_seam = t;
        no_seam.seams.clear();
        let diff = Arc::new(no_seam.compile().unwrap());
        assert!(solver_ramped.set_garment(diff).is_err());
    }

    #[test]
    fn vbd_local_jet_derivatives_match_assembled_multilayer_seam_elements() {
        // Spec §5.1 #3 / Hostile Construction 27: isolate multi-layer seam Jet<3> derivatives
        // via sewn vs unsewn VbdSolver::local on a 4-panel nonmatching eased partial stack.
        use crate::garment::{
            GarmentTemplate,
            seam::{BoundaryRef, SeamSpec, Side},
            template::{Fabric, FabricProperties, Panel, Placement, TEMPLATE_FORMAT},
        };
        use crate::model::{Material, Pattern};

        let make_panel = |id: &str, width: f64, height: f64, nx: usize, ny: usize, z: f64| Panel {
            id: id.into(),
            name: id.into(),
            fabric: "cotton".into(),
            pattern: Pattern {
                width,
                height,
                nx,
                ny,
            },
            polygon: None,
            grain_degrees: 0.0,
            placement: Placement {
                translation: DVec3::new(0.0, 1.0, z),
                rotation_degrees: DVec3::ZERO,
            },
            layout_2d: None,
            layout_rotation_degrees: 0.0,
            pins: vec![],
            pin_points: vec![],
            cutting: Default::default(),
        };
        let rect_ref = |panel: &str, range: [f64; 2]| BoundaryRef {
            reversed: false,
            panel: panel.into(),
            side: Side::Top,
            edge: None,
            range,
        };

        let mut template = GarmentTemplate {
            format: TEMPLATE_FORMAT.into(),
            version: 2,
            fabrics: vec![Fabric {
                id: "cotton".into(),
                name: "cotton".into(),
                properties: FabricProperties::from(&Material::default()),
                provenance: Default::default(),
            }],
            panels: vec![
                make_panel("H", 0.30, 0.20, 4, 3, 0.0),
                make_panel("A", 0.30, 0.20, 5, 3, 0.05),
                make_panel("B", 0.45, 0.20, 7, 3, 0.10),
                make_panel("C", 0.15, 0.20, 3, 3, 0.15),
            ],
            seams: vec![
                SeamSpec {
                    id: "s_ha".into(),
                    a: rect_ref("H", [0.0, 1.0]),
                    b: rect_ref("A", [0.0, 1.0]),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: 50_000.0,
                    allow_ease: false,
                },
                SeamSpec {
                    id: "s_hb".into(),
                    a: rect_ref("H", [0.0, 1.0]),
                    b: rect_ref("B", [0.0, 1.0]),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![[0.35, 0.45]],
                    stiffness: 30_000.0,
                    allow_ease: true,
                },
                SeamSpec {
                    id: "s_hc".into(),
                    a: rect_ref("H", [0.2, 0.7]),
                    b: rect_ref("C", [0.0, 1.0]),
                    a_tail: vec![],
                    b_tail: vec![],
                    reverse_b: false,
                    notches: vec![],
                    stiffness: 75_000.0,
                    allow_ease: false,
                },
            ],
            ..GarmentTemplate::two_panel_demo()
        };
        template.tacks.clear();
        template.seam_folds.clear();
        template.seam_zippers.clear();
        template.seam_tears.clear();
        template.seam_strengths.clear();
        template.inactive_seams.clear();
        template.deactivated_panels.clear();

        let compiled_sewn = Arc::new(template.compile().expect("4-panel stack must compile"));
        let mut unsewn_template = template.clone();
        unsewn_template.seams.clear();
        let compiled_unsewn = Arc::new(unsewn_template.compile().expect("unsewn must compile"));

        let n = compiled_sewn.mesh.uv.len();
        assert_eq!(n, compiled_unsewn.mesh.uv.len());
        let mut x = compiled_sewn.initial_state.x.clone();
        for (v, p) in x.iter_mut().enumerate() {
            *p += 0.015
                * DVec3::new(
                    (1.7 * v as f64).sin(),
                    (2.3 * v as f64).cos(),
                    (3.1 * v as f64 + 0.4).sin(),
                );
        }

        let mut solver_sewn =
            VbdSolver::new(compiled_sewn.clone(), None, &compiled_sewn.initial_state).unwrap();
        let mut solver_unsewn = VbdSolver::new(
            compiled_unsewn.clone(),
            None,
            &compiled_unsewn.initial_state,
        )
        .unwrap();
        let settings = VbdSettings::default();
        let empty_contacts = solver_sewn
            .world
            .detect(&x, 0.006, &settings.contact)
            .unwrap();
        assert!(empty_contacts.contacts.is_empty());
        let empty_contacts_unsewn = solver_unsewn
            .world
            .detect(&x, 0.006, &settings.contact)
            .unwrap();
        assert!(empty_contacts_unsewn.contacts.is_empty());

        // Assemble global gradient and 3x3 diagonal Hessian blocks from CompiledSeam::elements.
        let mut g_global = vec![DVec3::ZERO; n];
        let mut h_diag = vec![DMat3::ZERO; n];
        for seam in &compiled_sewn.seams {
            for elem in seam.elements(&x) {
                let m = elem.dofs.len();
                for (i, &di) in elem.dofs.iter().enumerate() {
                    let vi = di / 3;
                    let ci = di % 3;
                    g_global[vi][ci] += elem.gradient[i];
                    for (j, &dj) in elem.dofs.iter().enumerate() {
                        if dj / 3 == vi {
                            let cj = dj % 3;
                            h_diag[vi].col_mut(cj)[ci] += elem.hessian[i * m + j];
                        }
                    }
                }
            }
        }

        let mut hub_vertices_checked = 0usize;
        for v in 0..n {
            let p_jet = [
                Jet::<3>::variable(x[v].x, 0),
                Jet::<3>::variable(x[v].y, 1),
                Jet::<3>::variable(x[v].z, 2),
            ];
            let j_sewn = solver_sewn.local(v, p_jet, &x, &empty_contacts, &settings, None);
            let j_unsewn =
                solver_unsewn.local(v, p_jet, &x, &empty_contacts_unsewn, &settings, None);
            let dg = DVec3::from_array(j_sewn.g) - DVec3::from_array(j_unsewn.g);
            let mut dh = DMat3::ZERO;
            for r in 0..3 {
                for c in 0..3 {
                    dh.col_mut(c)[r] = j_sewn.h[r][c] - j_unsewn.h[r][c];
                }
            }

            let g_tol = 1e-10 * g_global[v].length().max(1.0);
            assert!(
                (dg - g_global[v]).length() <= g_tol,
                "vertex {v}: VBD local gradient {dg:?} vs assembled {:?}",
                g_global[v]
            );

            let h_v = h_diag[v];
            let h_frob = (0..3)
                .flat_map(|r| (0..3).map(move |c| h_v.col(c)[r].powi(2)))
                .sum::<f64>()
                .sqrt();
            let dh_err = (0..3)
                .flat_map(|r| (0..3).map(move |c| (dh.col(c)[r] - h_v.col(c)[r]).powi(2)))
                .sum::<f64>()
                .sqrt();
            assert!(
                dh_err <= 1e-10 * h_frob.max(1.0),
                "vertex {v}: VBD local Hessian err {dh_err:.3e}"
            );

            if !solver_sewn.vertex_stitches[v].is_empty() {
                let c0 = dh.col(0)[0];
                assert!(c0 > 0.0, "sewn vertex {v}: diagonal Hessian must be > 0");
                let iso_tol = 1e-12 * c0.max(1.0);
                for r in 0..3 {
                    for c in 0..3 {
                        let expected = if r == c { c0 } else { 0.0 };
                        assert!(
                            (dh.col(c)[r] - expected).abs() <= iso_tol,
                            "sewn vertex {v}: non-isotropic seam Hessian block {dh:?}"
                        );
                    }
                }
                if v < compiled_sewn.panels[0].vertices.end
                    && compiled_sewn.mesh.uv[v].y.abs() < 1e-9
                    && compiled_sewn.mesh.uv[v].x > 0.06
                    && compiled_sewn.mesh.uv[v].x < 0.21
                {
                    hub_vertices_checked += 1;
                }
            }
        }
        assert!(
            hub_vertices_checked >= 2,
            "expected >= 2 multi-layer hub vertices checked on H.Top[0.2, 0.7]"
        );
    }
}
