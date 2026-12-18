//! Garment workspace: library | 3D | 2D patterns | properties.
use crate::render::{Camera, DrawModel, Viewport};
use eframe::egui::{self, Color32, Stroke, Vec2};
use fashioncraft::{
    fitting::{FittingProject, FittingScene},
    garment::{export, presets::GarmentKind},
    picking,
    vbd::{Grab, VbdMetrics, VbdSettings},
};
use std::{path::PathBuf, sync::mpsc, time::Duration};
#[path = "atelier/activation_ui.rs"]
mod activation_ui;
#[path = "atelier/agent_base_tools.rs"]
mod agent_base_tools;
#[path = "atelier/agent_hub.rs"]
mod agent_hub;
#[path = "atelier/agent_tools.rs"]
mod agent_tools;
#[path = "atelier/animation_export.rs"]
mod animation_export;
#[path = "atelier/animation_ui.rs"]
mod animation_ui;
#[path = "atelier/arrange_ui.rs"]
mod arrange_ui;
#[path = "atelier/arrangement_ui.rs"]
mod arrangement_ui;
#[path = "atelier/assistant_eval.rs"]
mod assistant_eval;
#[path = "atelier/assistant_keys.rs"]
mod assistant_keys;
#[path = "atelier/assistant_ui.rs"]
mod assistant_ui;
#[path = "atelier/authoring_smoke.rs"]
mod authoring_smoke;
#[path = "atelier/authoring_ui.rs"]
mod authoring_ui;
#[path = "atelier/avatar_library_ui.rs"]
mod avatar_library_ui;
#[path = "atelier/avatar_maker_ui.rs"]
mod avatar_maker_ui;
#[path = "atelier/avatar_shape_ui.rs"]
mod avatar_shape_ui;
#[path = "atelier/board.rs"]
mod board;
#[path = "atelier/board_display.rs"]
mod board_display;
#[path = "atelier/board_guides.rs"]
mod board_guides;
#[path = "atelier/board_hud.rs"]
mod board_hud;
#[path = "atelier/board_locks.rs"]
mod board_locks;
#[path = "atelier/board_measure.rs"]
mod board_measure;
#[path = "atelier/board_media.rs"]
mod board_media;
#[path = "atelier/board_welcome.rs"]
mod board_welcome;
#[path = "atelier/camera_props_ui.rs"]
mod camera_props_ui;
#[path = "atelier/camera_views.rs"]
mod camera_views;
#[path = "atelier/chinese.rs"]
mod chinese;
#[path = "atelier/chrome.rs"]
mod chrome;
#[path = "atelier/command_palette.rs"]
mod command_palette;
#[path = "atelier/commands.rs"]
mod commands;
#[path = "atelier/cutting_ui.rs"]
mod cutting_ui;
#[path = "atelier/demo.rs"]
mod demo;
#[path = "atelier/demo_cargo.rs"]
mod demo_cargo;
#[path = "atelier/demo_effects.rs"]
mod demo_effects;
#[path = "atelier/demo_grading.rs"]
mod demo_grading;
#[path = "atelier/demo_layered.rs"]
mod demo_layered;
#[path = "atelier/demo_looks.rs"]
mod demo_looks;
#[path = "atelier/demo_outfit.rs"]
mod demo_outfit;
#[path = "atelier/demo_vest.rs"]
mod demo_vest;
#[path = "atelier/dock.rs"]
mod dock;
#[path = "atelier/documents_ui.rs"]
mod documents_ui;
#[path = "atelier/drafting_ui.rs"]
mod drafting_ui;
#[path = "atelier/edges_3d.rs"]
mod edges_3d;
#[path = "atelier/environment_ui.rs"]
mod environment_ui;
#[path = "atelier/fabric_kit_ui.rs"]
mod fabric_kit_ui;
#[path = "atelier/fabrics_ui.rs"]
mod fabrics_ui;
#[path = "atelier/file_dialog.rs"]
mod file_dialog;
#[path = "atelier/garment_display.rs"]
mod garment_display;
#[path = "atelier/garment_files.rs"]
mod garment_files;
#[path = "atelier/gizmo.rs"]
mod gizmo;
#[path = "atelier/grading_ui.rs"]
mod grading_ui;
#[path = "atelier/graphics_ui.rs"]
mod graphics_ui;
#[path = "atelier/history_ui.rs"]
mod history_ui;
#[path = "atelier/home.rs"]
mod home;
#[path = "atelier/hover.rs"]
mod hover;
#[path = "atelier/i18n.rs"]
mod i18n;
#[path = "atelier/icons.rs"]
mod icons;
#[path = "atelier/issue_ui.rs"]
mod issue_ui;
#[path = "atelier/keymap.rs"]
mod keymap;
#[path = "atelier/layers_ui.rs"]
mod layers_ui;
#[path = "atelier/layout.rs"]
mod layout;
#[path = "atelier/library_ui.rs"]
mod library_ui;
#[path = "atelier/line_springs_ui.rs"]
mod line_springs_ui;
#[path = "atelier/measure.rs"]
mod measure;
#[path = "atelier/measure3d_ui.rs"]
mod measure3d_ui;
#[path = "atelier/menus.rs"]
mod menus;
#[path = "atelier/mesh_select.rs"]
mod mesh_select;
#[path = "atelier/native_menu.rs"]
mod native_menu;
#[path = "atelier/object_browser_ui.rs"]
mod object_browser_ui;
#[path = "atelier/palette_ui.rs"]
mod palette_ui;
#[path = "atelier/perf.rs"]
mod perf;
#[path = "atelier/pin_tool.rs"]
mod pin_tool;
#[path = "atelier/pins_ui.rs"]
mod pins_ui;
#[path = "atelier/pleats_ui.rs"]
mod pleats_ui;
#[path = "atelier/pose_ui.rs"]
mod pose_ui;
#[path = "atelier/quick_actions.rs"]
mod quick_actions;
#[path = "atelier/radial.rs"]
mod radial;
#[path = "atelier/redrape_ui.rs"]
mod redrape_ui;
#[path = "atelier/render_ui.rs"]
mod render_ui;
#[path = "atelier/rest.rs"]
mod rest;
#[path = "atelier/scene_ui.rs"]
mod scene_ui;
#[path = "atelier/script_ui.rs"]
mod script_ui;
#[path = "atelier/seam_break_ui.rs"]
mod seam_break_ui;
#[path = "atelier/seam_links.rs"]
mod seam_links;
#[path = "atelier/seams_ui.rs"]
mod seams_ui;
#[path = "atelier/segments_ui.rs"]
mod segments_ui;
#[path = "atelier/selection.rs"]
mod selection;
#[path = "atelier/selection_context.rs"]
mod selection_context;
#[path = "atelier/settings.rs"]
mod settings;
#[path = "atelier/sewing_ui.rs"]
mod sewing_ui;
#[path = "atelier/shapes_ui.rs"]
mod shapes_ui;
#[path = "atelier/shortcuts_ui.rs"]
mod shortcuts_ui;
#[path = "atelier/stage_settings.rs"]
mod stage_settings;
#[path = "atelier/steam_ui.rs"]
mod steam_ui;
#[path = "atelier/style_lines.rs"]
mod style_lines;
#[path = "atelier/texture_ui.rs"]
mod texture_ui;
#[path = "atelier/trace_pen.rs"]
mod trace_pen;
#[path = "atelier/trims_ui.rs"]
mod trims_ui;
#[cfg(test)]
#[path = "atelier/ui_preview.rs"]
mod ui_preview;
#[path = "atelier/update_ui.rs"]
mod update_ui;
#[path = "atelier/uv_editor_ui.rs"]
mod uv_editor_ui;
#[path = "atelier/vicu.rs"]
mod vicu;
#[path = "atelier/view_controls.rs"]
mod view_controls;
#[path = "atelier/window_tools.rs"]
mod window_tools;
#[path = "atelier/worker.rs"]
mod worker;
#[path = "atelier/workspace.rs"]
mod workspace;
#[path = "atelier/workspace_profiles.rs"]
mod workspace_profiles;
use authoring_ui::{AuthoringUi, Tool};

/// Where the main toolbar ends this frame, in the egui context's data (an f32).
const TOOLBAR_BOTTOM: &str = "toolbar.bottom";
use worker::Work;

/// Export is not atomic across artifacts: an error may leave earlier files.
/// Keep the fallible operation separate from status text so dispatch can report
/// the real outcome and CPU tests can exercise disk failures without a renderer.
fn export_session(
    project: &FittingProject,
    scene: &FittingScene,
    settings: &VbdSettings,
    output: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(output)?;
    export::write_artifacts(&project.template, &scene.garment, &scene.state, output)?;
    let mut p = project.clone();
    p.state = Some(scene.state.clone());
    p.simulation = Some(settings.clone());
    p.save(&output.join("fitting-project.json"))?;
    Ok(())
}

fn queue_work(sender: &mpsc::Sender<Work>, work: Work) -> Result<(), String> {
    sender
        .send(work)
        .map_err(|_| "The simulation worker is unavailable".to_owned())
}

fn camera() -> Camera {
    Camera {
        yaw: 0.10,
        pitch: 0.05,
        distance: 2.75,
        target: glam::Vec3::new(0., 0.95, 0.),
        ..Default::default()
    }
}
pub struct DocumentFiles {
    pub output: PathBuf,
    pub source: Option<PathBuf>,
    pub modified: bool,
    /// Open the Home screen over the document, unless the preferences say not to.
    pub home: bool,
    /// Warnings reported while loading `source` (e.g. legacy format or dropped drape cache).
    pub warnings: Vec<String>,
}
/// Target startup window geometry `(inner_size, outer_position)` in logical points on a monitor
/// of `monitor_size` at `monitor_origin`, keeping ~90% of the usable work area, capped at
/// `1500 × 940` and centered within the monitor bounds.
fn startup_window_geometry(
    monitor_origin: [f32; 2],
    monitor_size: [f32; 2],
    titlebar_h: f32,
    macos: bool,
) -> ([f32; 2], [f32; 2]) {
    let mw = monitor_size[0].max(320.);
    let mh = monitor_size[1].max(240.);
    let titlebar = titlebar_h.clamp(0., 64.);
    let (raw_top, raw_bottom) = if macos { (34., 52.) } else { (0., 48.) };
    let scale_inset = ((mh - 240.) / 560.).clamp(0.4, 1.);
    let top_inset = raw_top * scale_inset;
    let bottom_inset = raw_bottom * scale_inset;
    let work_w = mw;
    let work_h = (mh - top_inset - bottom_inset).max(mh * 0.80);

    let max_inner_w = (work_w - 16.).max(320.).min(mw);
    let max_inner_h = (work_h - titlebar).max(200.).min((mh - titlebar).max(200.));
    let inner_w = (work_w * 0.90)
        .min(1500.)
        .clamp(1040_f32.min(max_inner_w), max_inner_w);
    let inner_h = ((work_h * 0.90) - titlebar)
        .min(940.)
        .clamp(640_f32.min(max_inner_h), max_inner_h);

    let outer_w = inner_w;
    let outer_h = inner_h + titlebar;
    let pos_x = monitor_origin[0] + ((work_w - outer_w) * 0.5).max(0.);
    let pos_y = monitor_origin[1] + top_inset + ((work_h - outer_h) * 0.5).max(0.);
    ([inner_w, inner_h], [pos_x, pos_y])
}

pub fn run(
    project: FittingProject,
    scene: FittingScene,
    files: DocumentFiles,
    smoke: bool,
    drag_test: bool,
    perf_test: bool,
    authoring_test: bool,
) -> Result<(), String> {
    let output = files.output;
    let smoke_report = output.join("interaction.json");
    let authoring_report = output.join("authoring.json");
    let perf_report = output.join("ui-perf.json");
    let smoke_size = (smoke || drag_test || perf_test || authoring_test)
        .then(|| std::env::var("CLOTHCRAFT_SMOKE_SIZE").ok())
        .flatten()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
            ((1040..=3840).contains(&w) && (640..=2160).contains(&h))
                .then_some([w as f32, h as f32])
        });
    // macOS shows this as the running app's Dock icon, so it carries Apple's grid margin there;
    // elsewhere the tile fills the icon, as other apps' do.
    #[cfg(target_os = "macos")]
    let icon_png: &[u8] = include_bytes!("../assets/branding/fashioncraft-icon-macos.png");
    #[cfg(not(target_os = "macos"))]
    let icon_png: &[u8] = include_bytes!("../assets/branding/fashioncraft-icon.png");
    let icon = eframe::icon_data::from_png_bytes(icon_png)
        .map_err(|error| format!("Cannot decode the bundled app icon: {error}"))?;
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut descriptor = base(adapter);
            descriptor.required_features |= adapter.features()
                & (eframe::wgpu::Features::TIMESTAMP_QUERY | eframe::wgpu::Features::SUBGROUP);
            descriptor
        });
    }
    let options = eframe::NativeOptions {
        wgpu_options,
        renderer: eframe::Renderer::Wgpu,
        centered: true,
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            // Wayland's app_id (X11's WM_CLASS): the name of the installed .desktop entry, so
            // launchers and docks match the window to its icon. It defaults to the title.
            .with_app_id("io.github.opopina.fashioncraft")
            // Spacious centered startup fallback; adjusted to ~90% of the active monitor's
            // work area (up to 1500 × 940) once the display bounds arrive on the first frame.
            .with_inner_size(
                smoke_size
                    .or_else(demo::window_size)
                    .unwrap_or([1360., 820.]),
            )
            // A demo stays in front: macOS stops drawing a covered window, which would stall it.
            .with_window_level(if demo::window_size().is_some() {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            })
            .with_min_inner_size([1040., 640.]),
        ..Default::default()
    };
    eframe::run_native(
        "FashionCraft",
        options,
        Box::new(move |cc| {
            let render = cc.wgpu_render_state.clone().ok_or("wgpu unavailable")?;
            let gpu_device = (render.device.clone(), render.queue.clone());
            // A software adapter (WARP on a Windows without a graphics driver, llvmpipe on Linux)
            // runs "GPU" compute on the CPU anyway, slowly, and WARP crashed during a demo on a
            // Windows VM: simulate on the CPU there. GPU compute stays a choice in the settings.
            // FASHIONCRAFT_GPU_COMPUTE=0 or 1 chooses it outright, to test or to work round a driver.
            // A device that cannot run the solver's kernels (OpenGL, with WebGL 2's limits) gets
            // no GPU solver at all: the simulation runs on the CPU.
            let gpu_solver =
                fashioncraft::gpu_vbd::GpuVbd::supported(&render.adapter, &render.device);
            let gpu_compute = gpu_solver
                && match std::env::var("FASHIONCRAFT_GPU_COMPUTE").as_deref() {
                    Ok("0") => false,
                    Ok("1") => true,
                    _ => render.adapter.get_info().device_type != eframe::wgpu::DeviceType::Cpu,
                };
            // Preferences choose the theme and the startup display defaults, so
            // they are loaded and applied before the first frame is drawn.
            // Applying them afterwards would show a flash of the wrong theme.
            let detect_system_language = !smoke
                && !drag_test
                && !perf_test
                && !authoring_test
                && demo::window_size().is_none()
                && std::env::var_os("FASHIONCRAFT_ASSISTANT_EVAL").is_none();
            let prefs = settings::load_for_startup(
                &output.join(settings::FILE_NAME),
                detect_system_language,
            );
            settings::apply(&cc.egui_ctx, &prefs);
            // Copy the startup values out before `prefs` moves into the struct.
            let (wire, seam_links) = (prefs.wireframe, prefs.seam_links);
            let (dt, iterations) = (prefs.dt, prefs.iterations);
            let ui_lang = prefs.language;
            let simulation = project.simulation.clone().unwrap_or(VbdSettings {
                dt,
                iterations,
                friction: environment_ui::DEFAULT_FRICTION,
                ..Default::default()
            });
            let mut authoring = AuthoringUi {
                tool: if drag_test || perf_test {
                    Tool::Grab
                } else {
                    Tool::Edit
                },
                ..Default::default()
            };
            authoring.board.snap_mm = prefs.snap_mm;
            let camera_fov_degrees = prefs.camera_fov_degrees;
            let (tx, receive) =
                worker::start(gpu_solver.then(|| (render.device.clone(), render.queue.clone())))?;
            let m = project
                .template
                .panels
                .iter()
                .find_map(|p| p.polygon.as_ref())
                .map(|p| p.meshing_settings())
                .unwrap_or_default();
            let home = home::HomeUi::new(
                files.home && prefs.home_at_startup && demo::window_size().is_none(),
            );
            let mut document = documents_ui::DocumentUi::new(&output, files.source, files.modified);
            document.converts_legacy = files
                .warnings
                .iter()
                .any(|w| w == fashioncraft::fitting::LEGACY_DOCUMENT_WARNING);
            let mut startup_status: String =
                i18n::tr(ui_lang, "Ready · Space to start the simulation").into();
            for warning in &files.warnings {
                startup_status.push_str(" · ");
                startup_status.push_str(warning);
            }
            Ok(Box::new(Atelier {
                home,
                dialogs: file_dialog::PendingDialogs::with_context(cc.egui_ctx.clone()),
                document,
                issue: Default::default(),
                update: Default::default(),
                quick: Default::default(),
                authoring,
                prefs,
                settings_open: false,
                prefs_dirty: false,
                prefs_kept: demo::window_size().is_some(),
                inspector_tab: chrome::InspectorTab::Piece,
                authoring_smoke: authoring_test.then(authoring_smoke::Smoke::new),
                demo: demo::Demo::from_env(&output),
                // A demo and the smoke tests click the in-window menus.
                native_menu: (!(smoke || drag_test || perf_test || authoring_test)
                    && demo::window_size().is_none())
                .then(|| {
                    native_menu::watch_paste_key();
                    native_menu::NativeMenu::install(&cc.egui_ctx)
                })
                .flatten(),
                menu_windows: Default::default(),
                demo_points: Default::default(),
                demo_points_before: Default::default(),
                window_checked: false,
                agent: agent_hub::AgentHub::new(output.clone()),
                assistant: Default::default(),
                mesh_mm: m.target_edge_m * 1000.,
                anisotropy: m.anisotropy,
                mesh_axis: m.axis_degrees,
                project,
                smoke_initial: if drag_test {
                    scene.state.x.clone()
                } else {
                    Vec::new()
                },
                simulated: None,
                dock: dock::DockUi {
                    keep_drawer: smoke
                        || drag_test
                        || perf_test
                        || authoring_test
                        || demo::window_size().is_some(),
                    ..Default::default()
                },
                scene,
                output,
                viewport: Viewport::new(render),
                palette: Default::default(),
                profiles: Default::default(),
                // The tools live in each view's row, as in desktop cloth tools; the rail stays
                // for the smoke tests and demos that click it, and in Window › Tool rail.
                tools_visible: smoke
                    || drag_test
                    || perf_test
                    || authoring_test
                    || demo::window_size().is_some(),
                camera: Camera {
                    fov_degrees: camera_fov_degrees,
                    ..camera()
                },
                send: tx,
                receive,
                generation: 0,
                pending: false,
                playing: perf_test,
                wire,
                heat: false,
                seams: false,
                seam_links,
                clean_view: false,
                gpu: gpu_compute,
                gpu_device,
                settings: simulation,
                metrics: None,
                cadence: Default::default(),
                rest: Default::default(),
                simulation_error: None,
                status: startup_status,
                grab: None,
                grab_radius_px: 30.,
                grab_strength: 1.,
                drag_plane: None,
                alt_orbit_3d: false,
                smoke: smoke || drag_test || perf_test || authoring_test,
                perf: perf_test.then(perf::PerfRun::new),
                drag_test,
                smoke_point: None,
                smoke_tick: 0,
                smoke_started: std::time::Instant::now(),
                smoke_grabbed: false,
                smoke_applied: false,
                smoke_captured: false,
                frames: 0,
            }))
        }),
    )
    .map_err(|e| e.to_string())?;
    if drag_test {
        let report: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(smoke_report).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if report["passed"] != true {
            return Err(format!("UI drag smoke failed: {report}"));
        }
    }
    if authoring_test {
        let report: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(authoring_report).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if report["passed"] != true {
            return Err(format!("Authoring smoke failed: {report}"));
        }
    }
    if perf_test {
        let report: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(perf_report).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if report["passed"] != true {
            return Err(format!("UI realtime check failed: {report}"));
        }
    }
    Ok(())
}
struct Atelier {
    profiles: workspace_profiles::ProfileUi,
    tools_visible: bool,
    /// The menus in macOS's menu bar; None keeps them in the window (other systems, demos
    /// and smoke tests).
    native_menu: Option<native_menu::NativeMenu>,
    /// Windows the macOS menu bar opens for entries the in-window menus show inline.
    menu_windows: native_menu::MenuWindows,
    palette: command_palette::Palette,
    cadence: perf::Cadence,
    /// Pauses a simulation whose cloth has come to rest, until the next change.
    rest: rest::RestWatch,
    simulation_error: Option<String>,
    issue: issue_ui::IssueUi,
    /// Help › Check for updates…, the start-up check and its notice.
    update: update_ui::UpdateUi,
    quick: quick_actions::QuickActions,
    dialogs: file_dialog::PendingDialogs,
    document: documents_ui::DocumentUi,
    /// Window › Home, and the card FashionCraft starts with.
    home: home::HomeUi,
    authoring: AuthoringUi,
    /// Loaded from `output/preferences.json` before the first frame and saved
    /// after a preference edit or workspace drag is complete.
    prefs: settings::Preferences,
    /// Whether the preferences window is currently open.
    settings_open: bool,
    prefs_dirty: bool,
    /// A demo window (`FASHIONCRAFT_DEMO`) changes the language, the layout and the display
    /// for its script, and never saves them: the person's own preferences stay as they left
    /// them, also after the demo ends in this window.
    prefs_kept: bool,
    inspector_tab: chrome::InspectorTab,
    authoring_smoke: Option<authoring_smoke::Smoke>,
    /// A scripted demo driving the interface (`FASHIONCRAFT_DEMO`).
    demo: Option<demo::Demo>,
    /// Controls that report themselves for the interface tests, this frame and the last, so
    /// a demo can aim at them too.
    demo_points: std::collections::HashMap<String, egui::Pos2>,
    demo_points_before: std::collections::HashMap<String, egui::Pos2>,
    /// Whether the window was checked against its screen at start (see `ui`).
    window_checked: bool,
    /// AI agents' tool calls and the loopback server for `fashioncraft-cli mcp`.
    agent: agent_hub::AgentHub,
    /// Window › Assistant.
    assistant: assistant_ui::AssistantUi,
    perf: Option<perf::PerfRun>,
    mesh_mm: f64,
    anisotropy: f64,
    mesh_axis: f64,
    project: FittingProject,
    scene: FittingScene,
    output: PathBuf,
    viewport: Viewport,
    camera: Camera,
    send: mpsc::Sender<Work>,
    receive: worker::Latest,
    generation: u64,
    pending: bool,
    playing: bool,
    wire: bool,
    heat: bool,
    seams: bool,
    seam_links: bool,
    clean_view: bool,
    gpu: bool,
    /// The window's wgpu device and queue, for GPU work outside the simulation worker (the
    /// animation recording thread).
    gpu_device: (eframe::wgpu::Device, eframe::wgpu::Queue),
    settings: VbdSettings,
    metrics: Option<VbdMetrics>,
    status: String,
    grab: Option<Grab>,
    grab_radius_px: f32,
    grab_strength: f64,
    drag_plane: Option<(glam::DVec3, glam::DVec3)>,
    alt_orbit_3d: bool,
    smoke: bool,
    frames: u32,
    drag_test: bool,
    smoke_point: Option<egui::Pos2>,
    smoke_tick: u32,
    smoke_started: std::time::Instant,
    smoke_grabbed: bool,
    smoke_applied: bool,
    smoke_captured: bool,
    smoke_initial: Vec<glam::DVec3>,
    /// The garment and body the cloth last moved on ([`Atelier::sim_signature`]); a paused
    /// simulation whose scene differs is out of date.
    simulated: Option<(usize, usize)>,
    /// The dock's session state: flyout, last layout, avatar tab.
    dock: dock::DockUi,
}
/// Retired worker generations cannot overwrite an edit or a restored preview.
fn current_worker_result(done: Option<worker::Done>, generation: u64) -> Option<worker::Done> {
    done.filter(|d| d.generation == generation)
}
impl Atelier {
    /// The only live dispatch route for registry actions. All external
    /// adapters must recheck this snapshot rather than trusting cached UI
    /// availability from an earlier frame.
    fn command_context(&self) -> commands::CapabilityContext {
        commands::CapabilityContext {
            // An empty project is a document too: pieces are drawn and saved in it.
            document_loaded: true,
            selected_panel: self.authoring.selected.as_ref().is_some_and(|id| {
                self.project
                    .template
                    .panels
                    .iter()
                    .any(|panel| &panel.id == id)
            }),
            // Optimistic availability only: a channel can disconnect and
            // storage can fail after this snapshot. Dispatch checks both.
            worker_ready: true,
            filesystem_ready: true,
            playing: self.playing,
            pending: self.pending,
        }
    }

    /// Success for simulation commands means a request was queued; worker
    /// completion and solver errors arrive asynchronously. Synchronous actions
    /// report their actual result, including compile and filesystem failures.
    fn dispatch_command(
        &mut self,
        id: commands::CommandId,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        use commands::CommandId as Id;
        commands::availability(id, self.command_context())
            .map_err(|reason| reason.message().to_owned())?;
        if self.project.avatar_removed
            && matches!(
                id,
                Id::MeasureBodyTape
                    | Id::MeasureBodyHeight
                    | Id::MeasureBodyGirth
                    | Id::OpenPose
                    | Id::RestPose
                    | Id::LoadPoseFile
                    | Id::SavePoseFile
                    | Id::PlayAnimation
                    | Id::RecordAnimation
                    | Id::OpenAnimation
                    | Id::ImportBvh
                    | Id::OpenAvatarEditor
                    | Id::ToggleArrangementPoints
                    | Id::ToggleSkeleton
                    | Id::TracePen3d
                    | Id::SaveAvatar
                    | Id::AttachPins
            )
        {
            return Err("There is no avatar: import one first (File › Import)".into());
        }
        match id {
            Id::DeleteAvatar => {
                if self.project.avatar_removed {
                    return Err("There is no avatar to delete".into());
                }
                if self.pending {
                    return Err("Wait for the current step to finish, then try again".into());
                }
                self.playing = false;
                let mut project = self.project.clone();
                project.avatar_removed = true;
                project.avatar_pose = None;
                project.avatar_animation = None;
                // Only the body changes: build the bodiless collider from a fresh compile.
                let mut probe = project.clone();
                probe.state = None;
                probe.mesh_signature = None;
                let scene = probe.compile()?;
                self.scene.collider = scene.collider;
                self.project = project;
                self.generation += 1;
                self.document.dirty = true;
                self.issue.invalidate();
                self.metrics = None;
                self.grab = None;
                self.status =
                    "Avatar deleted · the cloth hangs on its own; import an avatar to bring one back"
                        .into();
            }
            Id::ToggleSimulation | Id::StepSimulation
                if !self.playing && self.scene.garment.mesh.uv.is_empty() =>
            {
                return Err(i18n::tr(self.prefs.language, home::NOTHING_TO_SIMULATE).into());
            }
            Id::ExportSession
            | Id::ExportPointCache
            | Id::ExportObjSequence
            | Id::ExportGltf
            | Id::ExportDxfAama
            | Id::ExportObj
            | Id::ExportObjSelected
            | Id::ExportMdd
            | Id::ExportMddZUp
            | Id::ExportUsd
            | Id::ExportFbx
            | Id::ExportAlembic
            | Id::SnapshotPatterns
            | Id::SaveGarment
                if self.project.template.panels.is_empty() =>
            {
                return Err(i18n::tr(self.prefs.language, home::NOTHING_TO_EXPORT).into());
            }
            Id::ShowHome => self.home.open = true,
            Id::ToggleSimulation => {
                if self.authoring.animation.recording() {
                    return Err("Recording · stop it from the timeline first".into());
                }
                // Each start counts the rest afresh.
                self.rest.reset();
                if self.playing {
                    self.playing = false;
                } else if self.prepare_simulation() {
                    self.playing = true;
                } else {
                    return Err(self.status.clone());
                }
                if !self.submit(ctx, false) {
                    return Err(self.status.clone());
                }
            }
            Id::StepSimulation => {
                if !self.prepare_simulation() {
                    return Err(self.status.clone());
                }
                if !self.step(ctx) {
                    return Err(self.status.clone());
                }
            }
            Id::ResetSimulation => {
                if !self.reset() {
                    return Err(self.status.clone());
                }
            }
            Id::ExportSession => {
                if !self.export() {
                    return Err(self.status.clone());
                }
            }
            Id::SplitView => self.prefs.workspace.mode = layout::ViewMode::Split,
            Id::GarmentView => self.prefs.workspace.mode = layout::ViewMode::Garment,
            Id::PatternView => self.prefs.workspace.mode = layout::ViewMode::Patterns,
            Id::ToggleInspector => {
                let workspace = &mut self.prefs.workspace;
                if workspace.inspector_open && workspace.dock.drawer_shown() {
                    workspace.inspector_open = false;
                } else {
                    workspace.show_inspector();
                }
            }
            Id::ResetLayout => self.prefs.workspace = Default::default(),
            Id::OpenPreferences => self.settings_open = true,
            Id::LoadTshirt => {
                if !self.preset(GarmentKind::Tshirt) {
                    return Err(self.status.clone());
                }
            }
            Id::LoadDress => {
                if !self.preset(GarmentKind::Dress) {
                    return Err(self.status.clone());
                }
            }
            Id::ToolFreehand => self.activate_freehand(),
            Id::ToolEdit
            | Id::ToolDraw
            | Id::ToolRectangle
            | Id::ToolEllipse
            | Id::ToolSector
            | Id::ToolInternalLine
            | Id::ToolSew
            | Id::ToolMove
            | Id::ToolRotate
            | Id::ToolGrab
            | Id::ToolMeasure
            | Id::ToolInspect
            | Id::ToolGraphic => {
                let (tool, rotate) =
                    command_palette::tool_for_command(id).ok_or("Unknown authoring tool")?;
                self.set_authoring_tool(tool, rotate);
            }
            Id::NewProject => self.new_document(ctx),
            Id::OpenProject => self.open_document(ctx, false),
            Id::SaveProject => {
                if !self.save_document(ctx, false) {
                    return Err(self.status.clone());
                }
            }
            Id::SaveProjectAs => {
                if !self.save_document(ctx, true) {
                    return Err(self.status.clone());
                }
            }
            Id::RecoverSnapshot => self.open_document(ctx, true),
            Id::ImportAvatar => self.open_avatar_import(ctx),
            Id::ImportDxf => self.open_pattern_import(),
            Id::ImportDxfAama => self.open_dxf_aama_import(),
            Id::ImportSvg => self.open_svg_import(),
            Id::OpenTemplates => self.open_template_browser(ctx),
            Id::Undo => self.undo_edit(false),
            Id::Redo => self.undo_edit(true),
            Id::ViewFront
            | Id::ViewBack
            | Id::ViewAvatarRight
            | Id::ViewAvatarLeft
            | Id::ViewTop
            | Id::ViewBottom
            | Id::ViewThreeQuarterRight
            | Id::ViewThreeQuarterLeft => {
                let view = match id {
                    Id::ViewFront => crate::render::PresetView::Front,
                    Id::ViewBack => crate::render::PresetView::Back,
                    Id::ViewAvatarRight => crate::render::PresetView::Left,
                    Id::ViewAvatarLeft => crate::render::PresetView::Right,
                    Id::ViewTop => crate::render::PresetView::Top,
                    Id::ViewBottom => crate::render::PresetView::Bottom,
                    Id::ViewThreeQuarterRight => crate::render::PresetView::ThreeQuarterLeft,
                    _ => crate::render::PresetView::ThreeQuarterRight,
                };
                self.camera.apply_preset(view);
            }
            Id::FrameView => self.frame_selection_or_all(),
            Id::ToggleAvatar => {
                self.prefs.garment_display.avatar = !self.prefs.garment_display.avatar;
            }
            Id::ToggleGarment => {
                self.prefs.garment_display.garment = !self.prefs.garment_display.garment;
            }
            Id::IsolateSelection => self.toggle_isolation(),
            Id::StrainMap | Id::StressMap | Id::PressureMap => {
                // One fit map at a time: picking another one switches to it.
                let display = &mut self.prefs.garment_display;
                let shown = self.heat.then_some(if display.pressure {
                    Id::PressureMap
                } else if display.strain_fabric {
                    Id::StressMap
                } else {
                    Id::StrainMap
                });
                if shown == Some(id) {
                    self.heat = false;
                } else {
                    self.heat = true;
                    display.pressure = id == Id::PressureMap;
                    if id != Id::PressureMap {
                        display.strain_fabric = id == Id::StressMap;
                    }
                }
            }
            Id::BodyComfortMap => {
                self.prefs.garment_display.body_comfort = !self.prefs.garment_display.body_comfort;
            }
            Id::ImportPointCache => self.import_point_cache()?,
            Id::AddSpiral => {
                if !self.add_spiral() {
                    return Err(self.status.clone());
                }
            }
            Id::AddInternalRectangle => {
                self.add_internal_shape(
                    fashioncraft::garment::shapes2d::InternalShapeKind::Rectangle,
                )?;
            }
            Id::AddInternalEllipse => {
                self.add_internal_shape(
                    fashioncraft::garment::shapes2d::InternalShapeKind::Ellipse,
                )?;
            }
            Id::CheckSewingLength => self.check_sewing_lengths()?,
            Id::AddZipper | Id::AddTopstitch => {
                let (panel, edge) = self
                    .selected_segment()
                    .ok_or("Select an outline segment first")?;
                if !self.add_segment_trim(&panel, &edge, id == Id::AddZipper) {
                    return Err(self.status.clone());
                }
            }
            Id::ToggleSmartGuides => {
                self.authoring.board.smart_guides = !self.authoring.board.smart_guides;
            }
            Id::ToggleSnapToGrid => self.authoring.board.snap = !self.authoring.board.snap,
            Id::ToggleSnapToPattern => {
                self.authoring.board.snap_pattern = !self.authoring.board.snap_pattern;
            }
            Id::SaveGarment => self.save_garment()?,
            Id::AddGarment => self.add_garment()?,
            Id::SavePoseFile => self.save_pose_file()?,
            Id::LoadPoseFile => self.load_pose_file()?,
            Id::MeasureBodyTape
            | Id::MeasureBodyHeight
            | Id::MeasureBodyGirth
            | Id::MeasureGarmentLine
            | Id::MeasureGarmentGirth => {
                let kind = measure3d_ui::MeasureKind::of(id).ok_or("Unknown measurement")?;
                self.start_measuring(kind);
            }
            Id::StyleTexturedThick | Id::StyleTextured | Id::StylePlain | Id::StyleTranslucent => {
                use garment_display::GarmentStyle;
                self.prefs.garment_display.style = match id {
                    Id::StyleTexturedThick => GarmentStyle::TexturedThick,
                    Id::StyleTextured => GarmentStyle::Textured,
                    Id::StyleTranslucent => GarmentStyle::Translucent,
                    _ => GarmentStyle::Plain,
                };
            }
            Id::GizmoWorldAxes | Id::GizmoLocalAxes | Id::GizmoScreenAxes => {
                use gizmo::GizmoAxes;
                self.prefs.gizmo_axes = match id {
                    Id::GizmoLocalAxes => GizmoAxes::Local,
                    Id::GizmoScreenAxes => GizmoAxes::Screen,
                    _ => GizmoAxes::World,
                };
            }
            Id::CameraProperties => {
                self.authoring.camera_props.open = !self.authoring.camera_props.open;
            }
            Id::Pleats => self.open_pleats(false),
            Id::SinglePleat => self.open_pleats(true),
            Id::SelectAllSeams => {
                let count = self.project.template.seams.len();
                if count == 0 {
                    return Err("There are no seams".into());
                }
                self.authoring.selection.all_seams = true;
                self.authoring.selection.seam = None;
                self.prefs.workspace.show_inspector();
                self.status = format!(
                    "{} selected · switch them off, on or delete them under Existing seams",
                    garment_display::counted(count, "seam", "seams")
                );
            }
            Id::ActivateAllSeams => {
                let seams: Vec<String> = self
                    .project
                    .template
                    .inactive_seams
                    .iter()
                    .cloned()
                    .collect();
                if seams.is_empty() {
                    return Err("Every seam is on already".into());
                }
                self.edit(fashioncraft::authoring::Command::SetSeamsActive {
                    seams,
                    active: true,
                });
            }
            Id::Reset2dArrangement => self.reset_2d_arrangement(),
            Id::GraphicOn3dGarment => self.start_graphic_3d(),
            Id::Puckering => self.pucker_selected()?,
            Id::Steam => self.open_steam(),
            Id::MeasureFabric => self.open_fabric_kit(),
            Id::Piping => self.pipe_selected()?,
            Id::FrayEdge => self.fray_selected()?,
            Id::SubdivideMesh => self.subdivide_selection()?,
            Id::SuperimposeSide => self.superimpose_side()?,
            Id::EditTexture2d | Id::EditTexture3d => self.open_texture_edit(),
            Id::UvEditor => self.open_uv_editor(),
            Id::PackUvIslands => self.pack_uv_islands()?,
            Id::AutomaticUvLayout => self.automatic_uv_layout(),
            Id::OpenTrim => self.open_trim(),
            Id::AddAvatarObject => self.add_avatar_object(),
            Id::StyleLineEdit => self.start_style_lines(style_lines::StyleMode::Edit),
            Id::StyleLineMove => self.start_style_lines(style_lines::StyleMode::Move),
            Id::StyleLineScale => self.start_style_lines(style_lines::StyleMode::Scale),
            Id::StyleLineDraw => self.start_style_lines(style_lines::StyleMode::Draw),
            Id::ReDrape => self.redrape()?,
            Id::AutoFit => self.auto_fit()?,
            Id::RunPythonScript => self.open_python_script(),
            Id::PhotorealRender => self.open_photoreal_render(),
            Id::GradingTable => self.open_grading(),
            Id::PointsOfMeasure => self.open_points_of_measure(),
            Id::ToggleGradePoint => self.toggle_grade_point(),
            Id::GradingReview => self.toggle_grading_review(),
            Id::NextSize => self.step_shown_size(true),
            Id::PreviousSize => self.step_shown_size(false),
            Id::HighQualityView => {
                let display = &mut self.prefs.garment_display;
                display.high_quality = !display.high_quality;
                self.status = if display.high_quality {
                    "High-quality 3D view: drawn at twice the resolution".into()
                } else {
                    "Standard 3D view".into()
                };
            }
            Id::ConvertToQuads | Id::ConvertToTriangles => {
                let panels = self.selected_panels();
                let quads = id == Id::ConvertToQuads;
                if self.edit(fashioncraft::authoring::Command::SetMeshQuads { panels, quads }) {
                    self.status = if quads {
                        "Meshed as quads along the grain".into()
                    } else {
                        "Meshed as triangles".into()
                    };
                }
            }
            Id::SelectMeshBrush => self.start_mesh_select(mesh_select::SelectShape::Brush),
            Id::SelectMeshBox => self.start_mesh_select(mesh_select::SelectShape::Box),
            Id::SelectMeshLasso => self.start_mesh_select(mesh_select::SelectShape::Lasso),
            Id::TearSeam => self.tear_chosen_seam()?,
            Id::EditTears => self.edit_tears()?,
            Id::TraceShape => self.trace_selected_shape()?,
            Id::CutAndExtend => self.cut_and_extend_selected()?,
            Id::PleatSewing => {
                let (panel, line) = self
                    .selected_internal_line()
                    .ok_or("Select a line of a set of pleats on the board first")?;
                let group = self
                    .project
                    .template
                    .panels
                    .iter()
                    .find(|p| p.id == panel)
                    .and_then(|p| p.polygon.as_ref())
                    .and_then(|poly| poly.lines.iter().find(|l| l.id == line))
                    .and_then(|l| l.group.clone())
                    .ok_or("Select a line of a set of pleats on the board first")?;
                if self.edit(fashioncraft::authoring::Command::TackPleats { panel, group }) {
                    self.status = "Pleats tacked shut at their segment".into();
                }
            }
            Id::FoldArrangement => {
                let (panel, line) = self
                    .selected_internal_line()
                    .ok_or("Select an internal line on the board first")?;
                self.fold_arrange(&panel, &line, false);
            }
            Id::FreeSewing => self.sewing_mode(false, true)?,
            Id::ChainSegmentSewing => self.sewing_mode(true, false)?,
            Id::ChainFreeSewing => self.sewing_mode(true, true)?,
            Id::ShowPieceNames => {
                let display = &mut self.prefs.garment_display;
                display.piece_names = !display.piece_names;
            }
            Id::ShowToolNames => self.prefs.tool_names = !self.prefs.tool_names,
            Id::KeyboardShortcuts => shortcuts_ui::open(ctx),
            Id::SmoothCurve => self.smooth_selected_points()?,
            Id::AddTape => self.tape_selected_line()?,
            Id::AutoSewing => self.auto_sew()?,
            Id::SeamTaping => self.finish_selected_seam(true)?,
            Id::SeamlineTopstitch => self.finish_selected_seam(false)?,
            Id::FreeTopstitch => self.topstitch_selected_line()?,
            Id::SplitSegment => self.split_selected_segment()?,
            Id::ShowInternalLines => {
                let display = &mut self.prefs.garment_display;
                display.internal_lines = !display.internal_lines;
            }
            Id::RefreshTextures => {
                self.authoring.graphic_images = Default::default();
                self.status = "Textures and graphics reloaded from their files".into();
            }
            Id::SaveAvatar => self.save_avatar()?,
            Id::CheckForUpdates => self.check_for_updates_now(ctx),
            Id::OpenUserManual | Id::OpenWhatsNew => {
                let page = if id == Id::OpenUserManual {
                    "#readme"
                } else {
                    "/commits/main"
                };
                ctx.open_url(egui::OpenUrl::new_tab(format!(
                    "{}{page}",
                    env!("CARGO_PKG_REPOSITORY")
                )));
            }
            Id::ShowPins => {
                let display = &mut self.prefs.garment_display;
                display.pins = !display.pins;
            }
            Id::ShowTrims => {
                let display = &mut self.prefs.garment_display;
                display.trims = !display.trims;
            }
            Id::ShowGraphics => {
                let display = &mut self.prefs.garment_display;
                display.graphics = !display.graphics;
            }
            Id::HighResolution | Id::LowResolution => {
                self.mesh_mm = if id == Id::HighResolution {
                    menus::HIGH_RESOLUTION_MM
                } else {
                    menus::LOW_RESOLUTION_MM
                };
                self.remesh();
                self.status = format!(
                    "Garment remeshed at {:.0} mm: {} vertices · the drape starts again from the arrangement",
                    self.mesh_mm,
                    self.scene.state.x.len()
                );
            }
            Id::PinBox | Id::PinLasso => {
                self.set_authoring_tool(authoring_ui::Tool::Grab, false);
                let pins = &mut self.authoring.pin_tool;
                pins.enabled = true;
                pins.tack = false;
                pins.lasso = id == Id::PinLasso;
                self.status = if pins.lasso {
                    "Pin: draw a lasso around the cloth to pin · Cmd+lasso removes pins"
                } else {
                    "Pin: drag a box over the cloth to pin · Cmd+drag removes pins"
                }
                .into();
            }
            Id::SimulationProperties => {
                self.prefs.workspace.show_inspector();
                self.inspector_tab = chrome::InspectorTab::Simulation;
            }
            Id::TechnicalView => {
                self.prefs.garment_display.schematic = !self.prefs.garment_display.schematic;
            }
            Id::ToggleLibrary => self.authoring.library.open = !self.authoring.library.open,
            Id::OpenPose => self.authoring.pose.open = !self.authoring.pose.open,
            Id::OpenSceneObjects => self.authoring.scene.open = !self.authoring.scene.open,
            Id::OpenAnimation => {
                self.authoring.animation.open = !self.authoring.animation.open;
            }
            Id::PlayAnimation => self.toggle_animation_preview()?,
            Id::RecordAnimation => {
                if self.authoring.animation.recording() {
                    self.stop_animation_recording();
                } else {
                    self.authoring.animation.open = true;
                    self.start_animation_recording(ctx)?;
                }
            }
            Id::DeleteAnimation => self.delete_animation()?,
            Id::ExportPointCache => self.export_point_cache()?,
            Id::ExportObjSequence => self.export_obj_sequence()?,
            Id::CaptureView3d => self.capture_view3d()?,
            Id::SnapshotPatterns => self.open_print(),
            Id::TracePen3d => self.open_trace_pen(),
            Id::CaptureVideo => self.capture_video()?,
            Id::ExportGltf => self.open_gltf_export(),
            Id::ExportDxfAama => self.open_dxf_aama_export(),
            Id::ExportObj => self.open_obj_export(false)?,
            Id::ExportObjSelected => self.open_obj_export(true)?,
            Id::ExportMdd => self.export_mdd(false)?,
            Id::ExportMddZUp => self.export_mdd(true)?,
            Id::ExportUsd => self.export_usd()?,
            Id::ExportFbx => self.open_fbx_export(),
            Id::ExportAlembic => self.export_alembic()?,
            Id::DraftTshirt => self.authoring.shirt_draft.open = !self.authoring.shirt_draft.open,
            Id::ToggleHistory => self.authoring.history_ui.open = !self.authoring.history_ui.open,
            Id::ToggleAssistant => self.assistant.open = !self.assistant.open,
            Id::DraftSkirt => self.authoring.skirt_draft.open = !self.authoring.skirt_draft.open,
            Id::ImportBvh => self.import_bvh()?,
            Id::AttachPins | Id::DetachPins => {
                let attached = matches!(id, Id::AttachPins);
                if self.edit(fashioncraft::authoring::Command::AttachPins { attached }) {
                    self.status = if attached {
                        "Pins attached to the avatar · they follow it while an animation records"
                    } else {
                        "Pins detached from the avatar"
                    }
                    .into();
                }
            }
            Id::DraftTrousers => {
                self.authoring.trousers_draft.open = !self.authoring.trousers_draft.open;
            }
            Id::ToggleObjectBrowser => {
                self.authoring.object_browser.open = !self.authoring.object_browser.open;
            }
            Id::OpenAvatarEditor => {
                self.authoring.avatar_shape.open = !self.authoring.avatar_shape.open;
            }
            Id::CreateMakeHumanAvatar => {
                self.authoring.avatar_maker.open = !self.authoring.avatar_maker.open;
            }
            Id::OpenAvatarLibrary => {
                self.authoring.avatar_library.open = !self.authoring.avatar_library.open;
            }
            Id::ToggleArrangementPoints => {
                self.authoring.arrangement.points = !self.authoring.arrangement.points;
            }
            Id::ClearSceneObjects => {
                if self.project.scene_objects.is_empty() {
                    return Err("The scene has no objects".into());
                }
                if !self.apply_scene_objects(vec![]) {
                    return Err(self.status.clone());
                }
            }
            Id::ToggleSkeleton => {
                self.authoring.pose.skeleton = !self.authoring.pose.skeleton;
            }
            Id::RestPose => {
                let mut pose = self
                    .project
                    .avatar_pose
                    .clone()
                    .ok_or("The avatar is already at rest")?;
                pose.pose = Default::default();
                if !self.apply_pose(pose) {
                    return Err(self.status.clone());
                }
            }
            Id::AddDiamondDart => {
                let panel = self
                    .authoring
                    .selected
                    .clone()
                    .ok_or("Select a panel first")?;
                let center = self
                    .piece_centre(&panel)
                    .ok_or("The piece has no mesh yet")?;
                if !self.edit(fashioncraft::authoring::Command::DiamondDart {
                    panel,
                    center,
                    width: 0.03,
                    height: 0.15,
                }) {
                    return Err(self.status.clone());
                }
                self.status =
                    "Diamond dart (30 × 150 mm) added at the middle of the piece and sewn".into();
            }
            Id::ExtendLineEnds => {
                let (panel, line) = self
                    .authoring
                    .edge
                    .as_ref()
                    .and_then(|e| Some((e.panel.clone(), e.edge.clone()?)))
                    .ok_or("Select an internal line first")?;
                let mut extended = false;
                let mut dropped = 0usize;
                let mut last_ok_base: Option<String> = None;
                for at_start in [true, false] {
                    if self.edit(fashioncraft::authoring::Command::ExtendLine {
                        panel: panel.clone(),
                        line: line.clone(),
                        at_start,
                    }) {
                        extended = true;
                        let step_dropped = self.authoring.last_dropped_archived_seams;
                        dropped += step_dropped;
                        let base = if step_dropped > 0 {
                            self.status
                                .rsplit_once(" · ")
                                .map_or(self.status.as_str(), |(prefix, _)| prefix)
                                .to_owned()
                        } else {
                            self.status.clone()
                        };
                        last_ok_base = Some(base);
                    }
                }
                if !extended {
                    return Err(self.status.clone());
                }
                self.authoring.last_dropped_archived_seams = dropped;
                if let Some(base) = last_ok_base {
                    self.status = authoring_ui::status_with_archived_notice(base, dropped);
                }
            }
            Id::UnfoldPiece => {
                if !self.unfold_selected_segment() {
                    return Err(self.status.clone());
                }
            }
            Id::MergeAlongSeam => {
                let seam = self
                    .edge_seams()
                    .into_iter()
                    .next()
                    .ok_or("Select a sewn boundary first")?;
                if !self.merge_along_seam(seam) {
                    return Err(self.status.clone());
                }
            }
            Id::CutAndSew => {
                if !self.cut_and_sew_selected_line() {
                    return Err(self.status.clone());
                }
            }
            Id::SlashSpread => {
                if !self.slash_spread_selected_line() {
                    return Err(self.status.clone());
                }
            }
            Id::ReplaceOutline => {
                if !self.replace_outline_with_selected_shape() {
                    return Err(self.status.clone());
                }
            }
            Id::ArchivePieces => {
                let panels = self.selected_panels();
                self.edit(fashioncraft::authoring::Command::ArchivePanels { panels });
            }
            Id::RandomPieceColours => {
                self.prefs.garment_display.piece_colors = !self.prefs.garment_display.piece_colors;
            }
            Id::SelectAllPieces => self.select_all_pieces(),
            Id::CopyPieces => self.copy_panels(ctx),
            Id::PastePieces => {
                let clip = self
                    .authoring
                    .selection
                    .clipboard
                    .clone()
                    .ok_or("Nothing copied yet")?;
                self.paste_panels(clip, ctx);
            }
            Id::DeletePieces => {
                let resolution = selection::resolve_menu_delete_for(
                    &self.project.template,
                    &self.authoring,
                    self.prefs.language,
                );
                self.execute_delete_resolution(resolution)?;
            }
            Id::DuplicatePiece => {
                let panel = self
                    .authoring
                    .selected
                    .clone()
                    .ok_or("Select a panel first")?;
                self.edit(fashioncraft::authoring::Command::Duplicate { panel });
            }
            Id::DeactivatePieces | Id::DeactivatePiecesWithSeams | Id::ActivatePieces => {
                let ids = self.selected_panels();
                self.set_active(
                    &ids,
                    id != Id::ActivatePieces,
                    id == Id::DeactivatePiecesWithSeams,
                );
            }
            Id::FreezePieces => self.freeze_selected(true),
            Id::UnfreezePieces => self.freeze_selected(false),
            Id::StrengthenPieces => {
                let panels = self.selected_panels();
                // Toggle as a group: strengthen unless every selected piece already is.
                let on = !panels
                    .iter()
                    .all(|p| self.project.template.strengthened_panels.contains(p));
                self.edit(fashioncraft::authoring::Command::Strengthen { panels, on });
            }
            Id::SolidifyPieces => {
                let ids = self.selected_panels();
                let solid = ids.iter().all(|p| {
                    self.project
                        .template
                        .solidified_panels
                        .iter()
                        .any(|s| &s.panel == p)
                });
                self.set_solid(&ids, !solid);
            }
            Id::FlipPieceNormals => {
                let panels = self.selected_panels();
                self.edit(fashioncraft::authoring::Command::FlipNormals { panels });
            }
            Id::SuperimposeOver | Id::SuperimposeUnder => {
                let ids = self.selected_panels();
                self.superimpose_panels(&ids, id == Id::SuperimposeOver);
            }
            Id::AddButton | Id::AddButtonhole => {
                // As in other garment tools: choose it, then click where each one goes.
                let buttonhole = id == Id::AddButtonhole;
                if self.prefs.workspace.mode == layout::ViewMode::Garment {
                    // No pattern view to click in: one at the middle of the selected piece.
                    let panel = self
                        .authoring
                        .selected
                        .clone()
                        .ok_or("Select a panel first")?;
                    let centre = self
                        .piece_centre(&panel)
                        .ok_or("The piece has no mesh yet")?;
                    let command = self.trim_at(&panel, centre, buttonhole);
                    self.edit(command);
                    return Ok(());
                }
                self.set_authoring_tool(Tool::Edit, false);
                self.authoring.trim_placement = Some(buttonhole);
                self.status = i18n::tr(
                    self.prefs.language,
                    if buttonhole {
                        "Click on a piece in 2D to place a buttonhole · Esc when done"
                    } else {
                        "Click on a piece in 2D to place a button · Esc when done"
                    },
                )
                .into();
            }
            Id::FastenButtons => self.fasten(true),
            Id::AddGraphic => {
                let panel = self
                    .authoring
                    .selected
                    .clone()
                    .ok_or("Select a panel first")?;
                self.add_graphic(&panel);
            }
            Id::LockSelectedPieces => {
                self.apply_lock_action(board_locks::LockAction::LockSelected)?
            }
            Id::LockAllPieces => self.apply_lock_action(board_locks::LockAction::LockAll)?,
            Id::UnlockAllPieces => self.apply_lock_action(board_locks::LockAction::UnlockAll)?,
            Id::LockInternalLines => {
                self.apply_lock_action(board_locks::LockAction::LockInternalLines)?
            }
            Id::UnlockInternalLines => {
                self.apply_lock_action(board_locks::LockAction::UnlockInternalLines)?
            }
            Id::InvertSelection => self.invert_selection(),
            Id::ResetSelectedPieces3d => {
                let ids = self.selected_panels();
                self.reset_panels_3d(&ids);
            }
        }
        Ok(())
    }

    fn invoke_command(&mut self, id: commands::CommandId, ctx: &egui::Context) {
        if let Err(error) = self.dispatch_command(id, ctx) {
            self.status = error;
        }
    }

    fn step(&mut self, ctx: &egui::Context) -> bool {
        self.submit(ctx, true)
    }
    /// What the simulation runs on, to tell when a resting one should carry on.
    fn rest_key(&self) -> rest::RestKey {
        rest::RestKey {
            generation: self.generation,
            garment: std::sync::Arc::as_ptr(&self.scene.garment) as usize,
            collider: std::sync::Arc::as_ptr(&self.scene.collider) as usize,
            settings: self.settings.clone(),
            grabbing: self.grab.is_some(),
        }
    }
    /// Whether a simulation may pause itself at rest: not when asked not to, nor while a
    /// demo, a measurement or a recording counts on its clock.
    fn rest_allowed(&self) -> bool {
        self.prefs.sleep_at_rest
            && self.demo.is_none()
            && self.perf.is_none()
            && !self.smoke
            && !self.authoring.animation.recording()
    }
    /// The simulation is on but paused because the cloth is at rest.
    fn resting(&self) -> bool {
        self.playing && self.rest.asleep()
    }
    /// What the compiled garment and body are, by identity: a new one means the pattern, a
    /// seam, a fabric or the avatar changed.
    fn sim_signature(&self) -> (usize, usize) {
        (
            std::sync::Arc::as_ptr(&self.scene.garment) as usize,
            std::sync::Arc::as_ptr(&self.scene.collider) as usize,
        )
    }
    /// The simulation's state for the toolbar and the status bar.
    fn sim_ui_state(&self) -> rest::SimUiState {
        let stale = self
            .simulated
            .is_some_and(|signature| signature != self.sim_signature());
        rest::SimUiState::derive(
            self.project.template.panels.len(),
            self.playing,
            self.resting(),
            stale,
            rest::settling_progress(&self.scene.state.v),
        )
    }
    /// Takes the worker's latest step, if it finished since the last frame.
    fn take_simulation_result(&mut self) {
        let done = self.receive.lock().unwrap().take();
        if let Some(done) = current_worker_result(done, self.generation) {
            self.pending = false;
            match done.result {
                Ok((state, m)) => {
                    self.simulation_error = None;
                    self.simulated = Some(self.sim_signature());
                    self.document.dirty = true;
                    self.smoke_applied |= done.had_grab;
                    self.scene.state = state;
                    self.status = "Dynamic simulation · OGC contacts".into();
                    self.metrics = Some(m);
                    if self.playing
                        && self.rest_allowed()
                        && self
                            .rest
                            .observe(self.scene.state.time, &self.scene.state.v)
                    {
                        self.rest.sleep(self.rest_key());
                        self.status = i18n::tr(
                            self.prefs.language,
                            "At rest · the simulation carries on at the next change",
                        )
                        .into();
                    }
                    self.advance_pose_transition();
                    self.observe_seam_breaks();
                }
                Err(e) => {
                    self.playing = false;
                    self.simulation_error = Some(e.clone());
                    self.status = e;
                }
            }
        }
    }
    fn submit(&mut self, ctx: &egui::Context, once: bool) -> bool {
        // An empty project has nothing to simulate: the worker is not asked to build a solver.
        if self.scene.garment.mesh.uv.is_empty() {
            self.pending = false;
            if self.playing || once {
                self.playing = false;
                self.status = i18n::tr(self.prefs.language, home::NOTHING_TO_SIMULATE).into();
                return false;
            }
            return true;
        }
        // A resting simulation carries on once anything it runs on changes.
        if self.rest.asleep() && (!self.playing || !self.rest_allowed()) {
            self.rest.reset();
        } else {
            let key = self.rest_key();
            self.rest.wake_if_changed(&key);
        }
        let playing = self.playing && !self.rest.asleep();
        let scene = FittingScene {
            garment: self.scene.garment.clone(),
            collider: self.scene.collider.clone(),
            state: self.scene.state.clone(),
            quasistatic: false,
            next_dt: self.settings.dt,
        };
        let sent = queue_work(
            &self.send,
            Work {
                generation: self.generation,
                playing,
                once,
                scene,
                settings: self.settings.clone(),
                grab: self.grab.clone(),
                gpu: self.gpu,
                ctx: ctx.clone(),
            },
        );
        self.pending = sent.is_ok() && (playing || once);
        if let Err(error) = sent {
            self.playing = false;
            self.status = error;
            return false;
        }
        true
    }
    fn load(&mut self, p: FittingProject) -> bool {
        match p.compile() {
            Ok(scene) => {
                self.install_compiled_project(p, scene);
                true
            }
            Err(e) => {
                self.status = e;
                false
            }
        }
    }

    /// Install a previously compiled `FittingProject` + `FittingScene` (used by `load` and
    /// preflight-validated `ResetSimulation` so failed resets leave live state untouched).
    pub(super) fn install_compiled_project(&mut self, p: FittingProject, scene: FittingScene) {
        let ui_lang = self.prefs.language;
        self.document.dirty = true;
        self.authoring.sewing = Default::default();
        if let Some(poly) = p.template.panels.iter().find_map(|p| p.polygon.as_ref()) {
            let m = poly.meshing_settings();
            self.mesh_mm = m.target_edge_m * 1000.;
            self.anisotropy = m.anisotropy;
            self.mesh_axis = m.axis_degrees;
        }
        self.authoring
            .history
            .record_named(self.project.template.clone(), "Load");
        self.authoring.board.fitted = false;
        self.authoring.replace = false;
        self.authoring.draft.clear();
        self.authoring.tangents.clear();
        self.authoring.edge = None;
        self.authoring.board.clear_preview();
        self.authoring.preview = None;
        self.authoring.preview_state = None;
        self.authoring.error = None;
        self.authoring.fabric_draft = None;
        self.authoring.drag = None;
        self.authoring.ends.clear();
        self.authoring.selected = p.template.panels.first().map(|p| p.id.clone());
        self.authoring.drafting.line_panel = if self.authoring.tool == Tool::InternalLine {
            self.authoring.selected.clone()
        } else {
            None
        };
        self.scene = scene;
        self.issue.invalidate();
        let saved = p.animation_take.clone();
        self.project = p;
        self.restore_take(saved);
        self.generation += 1;
        self.playing = false;
        self.pending = false;
        self.metrics = None;
        self.grab = None;
        self.drag_plane = None;
        self.simulation_error = None;
        self.agent.blocker = None;
        self.rest.reset();
        self.status = i18n::tr(ui_lang, "New arrangement · run to assemble the seams").into();
    }
    fn preset(&mut self, kind: GarmentKind) -> bool {
        self.load(FittingProject::basic_on_avatar_of(&self.project, kind, 2))
    }
    fn reset(&mut self) -> bool {
        let mut p = self.project.clone();
        p.state = None;
        p.mesh_signature = None;
        p.prearrange = false;
        if !self.load(p) {
            return false;
        }
        // Ruffles have no place of their own on the body: they hang from their hem again.
        self.relay_hanging_details();
        true
    }
    fn remesh(&mut self) {
        let mut p = self.project.clone();
        p.state = None;
        p.mesh_signature = None;
        p.prearrange = false;
        for panel in &mut p.template.panels {
            if let Some(poly) = &mut panel.polygon {
                let mut m = poly.meshing_settings();
                m.target_edge_m = self.mesh_mm * 0.001;
                m.anisotropy = self.anisotropy;
                m.axis_degrees = self.mesh_axis;
                poly.meshing = Some(m);
            }
        }
        self.load(p);
    }
    fn export(&mut self) -> bool {
        if !self.commit_placement() {
            return false;
        }
        let result = export_session(&self.project, &self.scene, &self.settings, &self.output);
        let succeeded = result.is_ok();
        self.status = result.map_or_else(
            |e| e.to_string(),
            |_| i18n::trf!("Export: {}", self.output.display()),
        );
        succeeded
    }
    fn pick_and_drag(&mut self, response: &egui::Response, rect: egui::Rect) {
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let (origin, dir) = self.camera.ray(pos, rect);
            let mut best = f64::INFINITY;
            let mut picked = None;
            for (face, t) in self.scene.garment.mesh.triangles.iter().enumerate() {
                // Hidden or isolated-away cloth cannot be grabbed.
                if !self.cloth_face_shown(face) {
                    continue;
                }
                if let Some((d, w)) =
                    picking::ray_triangle(origin, dir, t.vertices.map(|i| self.scene.state.x[i]))
                    && d < best
                {
                    best = d;
                    picked = Some((t.vertices, w));
                }
            }
            if picked.is_some()
                && self.avatar_shown()
                && self.scene.collider.occludes_ray(origin, dir, best - 1e-5)
            {
                picked = None;
            }
            if let Some((vertices, weights)) = picked {
                let target = origin + best * dir;
                let (edge_origin, edge_dir) = self
                    .camera
                    .ray(pos + egui::vec2(self.grab_radius_px, 0.), rect);
                let radius = picking::ray_plane(edge_origin, edge_dir, target, dir)
                    .map_or(0., |edge| edge.distance(target));
                let patch = self
                    .scene
                    .garment
                    .panels
                    .iter()
                    .find(|panel| panel.vertices.contains(&vertices[0]))
                    .map_or_else(Vec::new, |panel| {
                        fashioncraft::vbd::grab::surface_patch(
                            &self.scene.garment.mesh,
                            &self.scene.state.x,
                            panel.triangles.clone(),
                            vertices,
                            target,
                            radius,
                        )
                    });
                self.grab = Some(Grab {
                    patch,
                    vertices,
                    weights,
                    target,
                    stiffness: 150. * self.grab_strength,
                });
                self.drag_plane = Some((target, dir));
                self.playing = true;
            }
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let (Some(g), Some((point, normal)), Some(pos)) = (
                &mut self.grab,
                self.drag_plane,
                response.interact_pointer_pos(),
            )
        {
            let (origin, dir) = self.camera.ray(pos, rect);
            if let Some(target) = picking::ray_plane(origin, dir, point, normal) {
                g.target = target;
            }
        }
        if !response.ctx.input(|i| i.pointer.primary_down()) {
            self.grab = None;
            self.drag_plane = None;
        }
    }
}
struct ToolbarState {
    language: i18n::Language,
    keymap: keymap::KeymapName,
    sim: rest::SimUiState,
    sew_ready: bool,
    animation: bool,
    undo_available: bool,
    redo_available: bool,
    can_open_palette: bool,
}

struct ToolbarRects {
    bottom: f32,
    #[cfg_attr(not(test), allow(dead_code))]
    brand_end_x: f32,
    play: egui::Rect,
    export: egui::Rect,
    assistant: egui::Rect,
    #[cfg_attr(not(test), allow(dead_code))]
    search: Option<egui::Rect>,
}

enum ToolbarAction {
    ToggleAnimation,
    Run(commands::CommandId),
    OpenPalette,
}

/// The toolbar's one primary action, in the simulation's state: muted with a reason when there
/// is nothing to simulate, "Simulate changes" with an amber dot when the pattern changed while
/// paused, Pause while it runs, a green "Settled" once the cloth is at rest.
fn sim_button(
    ui: &mut egui::Ui,
    sim: rest::SimUiState,
    sew_ready: bool,
    compact: bool,
    language: i18n::Language,
) -> egui::Response {
    use rest::SimUiState as S;
    let label = i18n::tr(
        language,
        match sim {
            S::Simulating { .. } => "⏸ Pause",
            S::Settled => "✓ Settled",
            S::Stale => "▶ Simulate changes",
            _ if sew_ready => "▶ Sew and simulate",
            _ => "▶ Simulate",
        },
    );
    let text = if compact {
        match sim {
            S::Simulating { .. } => workspace::symbols::PAUSE,
            S::Settled => workspace::symbols::SETTLED,
            _ => workspace::symbols::PLAY,
        }
    } else {
        label
    };
    let visuals = ui.visuals().clone();
    let (fill, ink, stroke) = match sim {
        S::Settled => (
            Color32::TRANSPARENT,
            workspace::ok_ink(&visuals),
            Stroke::new(1.5, workspace::ok_ink(&visuals)),
        ),
        S::Empty => (
            visuals.widgets.inactive.weak_bg_fill,
            visuals.weak_text_color(),
            Stroke::NONE,
        ),
        _ => (
            workspace::accent(&visuals),
            workspace::on_accent(&visuals),
            Stroke::NONE,
        ),
    };
    let button = egui::Button::new(egui::RichText::new(text).strong().color(ink))
        .fill(fill)
        .stroke(stroke)
        .min_size(Vec2::new(0., 26.));
    let space = i18n::tr(language, "Space");
    let response = ui.add_enabled(sim != S::Empty, button);
    if sim == S::Stale {
        ui.painter().circle_filled(
            response.rect.right_top() + Vec2::new(-4., 4.),
            3.5,
            workspace::warn_ink(&visuals),
        );
    }
    let tip = match sim {
        S::Settled => format!(
            "{} · {space}",
            i18n::tr(
                language,
                "At rest · the simulation carries on at the next change; click to pause"
            )
        ),
        S::Stale => format!(
            "{} · {space}",
            i18n::tr(
                language,
                "The pattern changed since the last drape; simulate to update it"
            )
        ),
        _ => format!("{label} · {space}"),
    };
    response.on_hover_text(tip).on_disabled_hover_text(i18n::tr(
        language,
        "Add or draft at least one piece to simulate",
    ))
}

fn show_toolbar(
    ui: &mut egui::Ui,
    state: ToolbarState,
    assistant_btn: impl FnOnce(&mut egui::Ui, bool) -> egui::Response,
) -> (ToolbarRects, Option<ToolbarAction>) {
    let mut action = None;
    let mut rects = None;
    let toolbar = egui::Panel::top("toolbar").show(ui, |ui| {
        ui.horizontal(|ui| {
            let brand = ui.label(
                egui::RichText::new("FASHIONCRAFT")
                    .size(15.)
                    .family(workspace::display_or_body(ui))
                    .extra_letter_spacing(0.5)
                    .color(workspace::app_ink(ui.visuals())),
            );
            let alpha = ui
                .label(
                    egui::RichText::new("ALPHA")
                        .small()
                        .extra_letter_spacing(1.)
                        .color(ui.visuals().warn_fg_color),
                )
                .on_hover_text(i18n::tr(
                    state.language,
                    "Early alpha · built on ClothCraft by erythrofr and contributors",
                ));
            let language = state.language;
            // Spanish labels run about a fifth longer: the bar turns to symbols sooner.
            let compact = ui.ctx().content_rect().width()
                < if language == i18n::Language::Spanish {
                    1260.
                } else {
                    1140.
                };
            ui.add_space(12.);
            // Design or Animation, as cloth tools switch between the two ways of working.
            let mode = ui.scope(|ui| {
                if workspace::mode_switch(
                    ui,
                    state.animation,
                    [i18n::tr(language, "Design"), i18n::tr(language, "Animation")],
                )
                .is_some()
                {
                    action = Some(ToolbarAction::ToggleAnimation);
                }
            });
            let brand_end_x = brand.rect.right().max(alpha.rect.right()).max(mode.response.rect.right());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let play = sim_button(ui, state.sim, state.sew_ready, compact, language);
                if play.clicked() {
                    action = Some(ToolbarAction::Run(commands::CommandId::ToggleSimulation));
                }
                let export_label = i18n::tr(language, "Export");
                let export_button = ui
                    .add(
                        egui::Button::new(if compact {
                            workspace::symbols::EXPORT
                        } else {
                            export_label
                        })
                        .min_size(Vec2::new(0., 26.)),
                    )
                    .on_hover_text(format!(
                        "{export_label}: {}",
                        i18n::tr(
                            language,
                            "Saves the JSON project, the patterns, the OBJ garment and the previews into the session folder."
                        )
                    ));
                if export_button.clicked() {
                    action = Some(ToolbarAction::Run(commands::CommandId::ExportSession));
                }
                for (id, available, icon, tip) in [
                    (
                        commands::CommandId::Redo,
                        state.redo_available,
                        icons::Icon::Redo,
                        "Redo",
                    ),
                    (
                        commands::CommandId::Undo,
                        state.undo_available,
                        icons::Icon::Undo,
                        "Undo",
                    ),
                ] {
                    let keys = keymap::effective_label(state.keymap, id)
                        .map(|k| format!(" · {}", keymap::shown(&k)))
                        .unwrap_or_default();
                    let clicked = ui
                        .add_enabled_ui(available, |ui| {
                            icons::icon_only(
                                ui,
                                icon,
                                26.,
                                false,
                                &format!("{}{keys}", i18n::tr(language, tip)),
                            )
                        })
                        .inner
                        .on_disabled_hover_text(i18n::tr(
                            language,
                            if id == commands::CommandId::Undo {
                                "Nothing to undo"
                            } else {
                                "Nothing to redo"
                            },
                        ))
                        .clicked();
                    if clicked {
                        action = Some(ToolbarAction::Run(id));
                    }
                }
                ui.add(egui::Separator::default().vertical().spacing(6.));
                let assistant = assistant_btn(ui, compact);
                if assistant.clicked() {
                    action = Some(ToolbarAction::Run(commands::CommandId::ToggleAssistant));
                }
                // The command search sits in the middle of the room left between them, and
                // only when there is room so right-hand action buttons never clip.
                let mut search_rect = None;
                let room = ui.available_width();
                if room >= 156. {
                    let search = (room - 16.).clamp(140., 340.);
                    ui.add_space(((room - search) * 0.5).max(8.));
                    let inner = ui.allocate_ui(Vec2::new(search, 26.), |ui| {
                        command_palette::launch_button(
                            ui,
                            state.can_open_palette,
                            i18n::tr(language, "Search commands"),
                            language,
                        )
                    });
                    search_rect = Some(inner.response.rect);
                    if inner.inner {
                        action = Some(ToolbarAction::OpenPalette);
                    }
                }
                rects = Some((brand_end_x, play.rect, export_button.rect, assistant.rect, search_rect));
            });
        });
    });
    let (brand_end_x, play, export, assistant, search) = rects.unwrap();
    (
        ToolbarRects {
            bottom: toolbar.response.rect.bottom(),
            brand_end_x,
            play,
            export,
            assistant,
            search,
        },
        action,
    )
}

#[cfg_attr(not(test), allow(dead_code))]
struct StatusBarRects {
    panel: egui::Rect,
    version: egui::Rect,
}

struct StatusBarState<'a> {
    language: i18n::Language,
    sim: rest::SimUiState,
    time_s: f64,
    dt_s: f64,
    speed: Option<f64>,
    gpu: bool,
    status: &'a str,
}

fn show_status_bar(
    ui: &mut egui::Ui,
    state: StatusBarState<'_>,
    view_mode: &mut layout::ViewMode,
) -> StatusBarRects {
    let StatusBarState {
        language,
        sim,
        time_s,
        dt_s,
        speed,
        gpu,
        status,
    } = state;
    let mut version_rect = egui::Rect::NOTHING;
    let panel = egui::Panel::bottom("status").show(ui, |ui| {
        ui.horizontal(|ui| {
            // The state as a dot and a word: grey with no pieces, amber when the pattern changed
            // while paused, fuchsia while simulating, green at rest, light grey when paused.
            use rest::SimUiState as S;
            let visuals = ui.visuals().clone();
            let (dot, word) = match sim {
                S::Empty => (visuals.weak_text_color().gamma_multiply(0.6), "No pieces"),
                S::Stale => (workspace::warn_ink(&visuals), "Pattern edited"),
                S::Simulating { .. } => (workspace::accent(&visuals), "Settling…"),
                S::Settled => (workspace::ok_ink(&visuals), "At rest"),
                S::Paused => (visuals.weak_text_color(), "Paused"),
            };
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.), egui::Sense::hover());
            ui.painter().circle_filled(dot_rect.center(), 3.5, dot);
            let word = match sim {
                S::Simulating { progress } => {
                    format!("{} {:.0} %", i18n::tr(language, word), progress * 100.)
                }
                _ => i18n::tr(language, word).to_owned(),
            };
            ui.add(
                egui::Label::new(egui::RichText::new(word).small().color(dot))
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selectable(false),
            )
            .on_hover_text(i18n::tr(
                language,
                match sim {
                    S::Stale => "Pattern edited · press Space to simulate",
                    S::Simulating { .. } => {
                        "A UI estimate from the cloth's settling speed, not a convergence proof"
                    }
                    S::Empty => "Add or draft at least one piece to simulate",
                    _ => "Simulation state",
                },
            ));
            ui.add_space(2.);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let version = ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("FashionCraft {}", env!("CARGO_PKG_VERSION")))
                            .small()
                            .weak(),
                    )
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selectable(false),
                );
                version_rect = version.rect;
                ui.add_space(6.);
                // The views: split, 3D only, 2D only, as icons.
                for (icon, hint, mode) in [
                    (icons::Icon::Sheet, "2D only", layout::ViewMode::Patterns),
                    (icons::Icon::ViewIso, "3D only", layout::ViewMode::Garment),
                    (icons::Icon::SplitView, "Split view", layout::ViewMode::Split),
                ] {
                    if icons::icon_only(
                        ui,
                        icon,
                        22.,
                        *view_mode == mode,
                        i18n::tr(language, hint),
                    )
                    .clicked()
                    {
                        *view_mode = mode;
                    }
                }
                if let Some(speed) = speed {
                    ui.add_space(8.);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(i18n::trf!("{:.0} steps/s · {:.2}×", speed / dt_s, speed))
                                .small()
                                .color(if speed >= 0.95 {
                                    ui.visuals().weak_text_color()
                                } else {
                                    ui.visuals().warn_fg_color
                                }),
                        )
                        .wrap_mode(egui::TextWrapMode::Extend)
                        .selectable(false),
                    )
                    .on_hover_text(i18n::tr(
                        language,
                        "Actual physical time advanced per wall-clock second. Independent of render FPS.",
                    ));
                }
                // Simulated time and where the solver runs, at rest as while simulating.
                ui.add_space(8.);
                let time = format!("{time_s:.2}");
                let time = if language == i18n::Language::Spanish {
                    time.replace('.', ",")
                } else {
                    time
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "{} {time} s · {}",
                            i18n::tr(language, "Time"),
                            if gpu { "GPU" } else { "CPU" }
                        ))
                        .small()
                        .weak(),
                    )
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selectable(false),
                )
                .on_hover_text(i18n::tr(
                    language,
                    "Simulated time, and whether the solver runs on the graphics card or the processor",
                ));
                let status = i18n::status(language, status);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(status.as_ref()).truncate())
                        .on_hover_text(status.as_ref());
                });
            });
        });
    });
    StatusBarRects {
        panel: panel.response.rect,
        version: version_rect,
    }
}

impl eframe::App for Atelier {
    /// Runs before every `ui`, and also while the window is minimised or covered (macOS draws
    /// no frames then), so an AI agent's calls are answered either way.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_dialogs(ctx);
        self.drive_agent(ctx);
        self.drive_assistant_eval(ctx);
        // `ui` steps the simulation; a hidden window still steps one an agent asked for.
        let hidden = ctx.input(|i| i.viewport().visible() == Some(false));
        if hidden
            && self.playing
            && matches!(
                self.agent.running,
                Some((_, agent_hub::Pending::Simulate { .. }))
            )
        {
            self.take_simulation_result();
            self.submit(ctx, false);
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    /// A clean quit takes the agents' connection file away at once.
    fn on_exit(&mut self) {
        self.agent.stop();
    }
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some(demo) = &mut self.demo {
            demo.input(input);
        }
        if let Some(smoke) = &mut self.authoring_smoke {
            smoke.input(input);
        }
        if !self.drag_test {
            return;
        }
        let Some(origin) = self.smoke_point else {
            return;
        };
        // Startup shader compilation may outlast a short render-frame script.
        // Keep the actual pointer held until the worker accepts a grabbed step;
        // wall-clock deadlines below still turn a stalled worker into a failure.
        if self.smoke_tick != 14 || self.smoke_applied || self.simulation_error.is_some() {
            self.smoke_tick += 1;
        }
        let tick = self.smoke_tick;
        let pos = origin + Vec2::new((tick.saturating_sub(2).min(12) * 5) as f32, 0.);
        if tick <= 15 {
            input.events.push(egui::Event::PointerMoved(pos));
        }
        if tick == 2 || tick == 15 {
            input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: tick == 2,
                modifiers: Default::default(),
            });
        }
        if tick >= 15 {
            self.playing = false;
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.begin_demo_frame(&ctx);
        i18n::Language::show(self.prefs.language);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(i18n::LANGUAGE_KEY), self.prefs.language));
        // Size and center the startup window inside ~90% of the active monitor's work area
        // (capped at 1500 × 940) so it never starts cramped or overflows under the taskbar/dock.
        // A demo or smoke run keeps the exact size it asked for.
        if !self.window_checked {
            let (monitor, outer, inner) = ctx.input(|i| {
                (
                    i.viewport().monitor_size,
                    i.viewport().outer_rect,
                    i.viewport().inner_rect,
                )
            });
            if let Some(monitor) = monitor {
                self.window_checked = true;
                let fixed_size = self.demo.is_some()
                    || self.smoke
                    || self.drag_test
                    || self.perf.is_some()
                    || self.authoring_smoke.is_some();
                if !fixed_size {
                    let titlebar_h = outer
                        .zip(inner)
                        .map(|(o, i)| (o.height() - i.height()).clamp(0., 64.))
                        .unwrap_or(28.);
                    let (target_size, target_pos) = startup_window_geometry(
                        [0., 0.],
                        [monitor.x, monitor.y],
                        titlebar_h,
                        cfg!(target_os = "macos"),
                    );
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size.into()));
                    if let Some(outer) = outer {
                        let offset = if outer.min.x >= -8.
                            && outer.max.x <= monitor.x + 8.
                            && outer.min.y >= -8.
                            && outer.max.y <= monitor.y + 8.
                        {
                            Vec2::ZERO
                        } else {
                            outer.center() - egui::pos2(monitor.x * 0.5, monitor.y * 0.5)
                        };
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                            egui::pos2(target_pos[0], target_pos[1]) + offset,
                        ));
                    }
                }
            }
        }
        // Placing buttons ends with Esc, another tool, or leaving the pattern view, however
        // the tool changed (several places set it directly).
        if self.authoring.trim_placement.is_some()
            && (self.authoring.tool != Tool::Edit
                || self.prefs.workspace.mode == layout::ViewMode::Garment
                || ctx.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            self.authoring.trim_placement = None;
        }
        if !ctx.input(|i| i.focused) {
            // A hidden/blurred viewport must not retain an unfinished placement.
            // Existing cancellation restores the captured drape and invalidates
            // stale worker responses; it does not record an authoring edit.
            self.cancel_preview();
            self.authoring.selection.placement_marquee = None;
        }
        if self.authoring.tool != Tool::Place {
            self.authoring.selection.placement_marquee = None;
        }
        let previous_preferences = self.prefs.clone();
        let previous_simulation = self.settings.clone();
        let profiles_blocked = self.profiles.open;
        let profile_path = self.output.join(workspace_profiles::FILE_NAME);
        let presentation = workspace_profiles::Snapshot::capture(
            &self.prefs,
            self.tools_visible,
            self.wire,
            self.seam_links,
        );
        if let Some(snapshot) = self.profiles.show(&ctx, &profile_path, &presentation) {
            snapshot.apply(
                &mut self.prefs,
                &mut self.tools_visible,
                &mut self.wire,
                &mut self.seam_links,
            );
        }
        let palette_idle = !profiles_blocked
            && !self.settings_open
            && !self.authoring.radial.blocked
            && !self.quick.blocked
            && !self.authoring.selection.board_menu_blocked
            && self.authoring.preview.is_none()
            && !self.authoring.board.gesture_active()
            && self.grab.is_none()
            && self.authoring.drag.is_none()
            && self.authoring.dart.is_none()
            && self.authoring.draft.is_empty()
            && self.authoring.ends.is_empty()
            && self.authoring.sewing.start.is_none()
            && self.authoring.sewing.sides.iter().all(Vec::is_empty);
        let can_open_palette = command_palette::can_launch(&ctx, palette_idle);
        if command_palette::launch_shortcut(&ctx, can_open_palette) {
            self.palette.begin();
        }
        // Retain the barrier on the closing frame so Enter/click cannot reach a tool.
        let palette_blocked = self.palette.open || profiles_blocked;
        let context = self.command_context();
        self.palette.language = self.prefs.language;
        self.palette.keymap = self.prefs.keymap;
        if let Some(command) = self.palette.show(&ctx, context) {
            self.invoke_command(command, &ctx);
        }
        if palette_blocked {
            ui.disable();
            self.authoring.radial.blocked = true;
            self.quick.blocked = true;
        } else {
            if let Some((tool, rotate)) = self.authoring.radial.show(
                &ctx,
                self.authoring.tool,
                self.authoring.rotate,
                self.authoring.selected.is_some(),
                self.has_3d_modal_tool(),
            ) {
                self.set_authoring_tool(tool, rotate);
            }
            self.quick_actions(&ctx);
            self.board_selection_context_menu(&ctx);
            self.sewing_context(&ctx);
            self.clipboard_shortcuts(&ctx);
            self.history_shortcuts(&ctx);
            if !self.authoring.radial.blocked && !self.quick.blocked {
                if ctx.input(|i| i.key_pressed(egui::Key::Space))
                    && !ctx.egui_wants_keyboard_input()
                {
                    self.invoke_command(commands::CommandId::ToggleSimulation, &ctx);
                }
                self.garment_display_shortcuts(&ctx);
                self.camera_shortcuts(&ctx);
            }
        }
        self.frames += 1;
        self.authoring.hover.promote(&ctx);
        self.take_simulation_result();
        self.run_native_menu(&ctx, palette_blocked);
        if self.native_menu.is_none() {
            egui::Panel::top("menubar").show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    workspace::menu_bar_style(ui);
                    self.menu_bar(ui, &ctx, can_open_palette);
                });
            });
        }
        let ctx_menu = ctx.clone();
        let undo_available =
            commands::availability(commands::CommandId::Undo, self.command_context()).is_ok();
        let redo_available =
            commands::availability(commands::CommandId::Redo, self.command_context()).is_ok();
        let sew_ready = self.authoring.ends.len() == 2 && !self.authoring.sewing.chain_mode;
        let language = self.prefs.language;
        let (toolbar_rects, toolbar_action) = show_toolbar(
            ui,
            ToolbarState {
                language,
                keymap: self.prefs.keymap,
                sim: self.sim_ui_state(),
                sew_ready,
                animation: self.authoring.animation.open,
                undo_available,
                redo_available,
                can_open_palette,
            },
            |ui, compact| self.assistant_toolbar_button(ui, compact),
        );
        demo::mark(&ctx, "toolbar.simulate", toolbar_rects.play);
        self.smoke_target("simulate", toolbar_rects.play.center());
        self.smoke_target("export", toolbar_rects.export.center());
        demo::mark(&ctx, "toolbar.assistant", toolbar_rects.assistant);
        match toolbar_action {
            Some(ToolbarAction::ToggleAnimation) => {
                self.invoke_command(commands::CommandId::OpenAnimation, &ctx_menu);
            }
            Some(ToolbarAction::Run(id)) => {
                self.invoke_command(id, &ctx_menu);
            }
            Some(ToolbarAction::OpenPalette) => {
                self.palette.begin();
            }
            None => {}
        }
        // Where the toolbar ends: windows such as the Assistant open below it.
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(TOOLBAR_BOTTOM), toolbar_rects.bottom));
        self.animation_tick(&ctx);
        let mut changed = false;
        if !palette_blocked {
            settings::window(&ctx, &mut self.settings_open, &mut self.prefs, &mut changed);
            self.scene_window(&ctx);
            self.obj_export_window(&ctx);
            self.gltf_export_window(&ctx);
            self.fbx_export_window(&ctx);
            self.print_window(&ctx);
            self.shortcuts_window(&ctx);
            self.avatar_maker_window(&ctx);
            self.avatar_library_window(&ctx);
            self.draft_window(&ctx);
            self.skirt_draft_window(&ctx);
            self.trousers_draft_window(&ctx);
            self.assistant_window(&ctx);
            self.camera_props_window(&ctx);
            self.pleats_window(&ctx);
            self.mesh_select_window(&ctx);
            self.texture_edit_window(&ctx);
            self.uv_editor_window(&ctx);
            self.script_window(&ctx);
            self.steam_window(&ctx);
            self.fabric_kit_window(&ctx);
            self.render_window(&ctx);
            self.grading_window(&ctx);
            self.native_menu_windows(&ctx, palette_idle);
        }
        if changed {
            // Apply immediately rather than on the next start: the window edits
            // the live `Preferences`, so anything less would leave the theme
            // switch looking broken until a restart. `apply` is idempotent.
            settings::apply(&ctx, &self.prefs);
            // The board reads its step at startup, so push the edited value
            // through here too; otherwise the control would persist without
            // taking effect, which is a stored value pretending to be live.
            self.authoring.board.snap_mm = self.prefs.snap_mm;
        }
        self.cadence.update(
            std::time::Instant::now(),
            self.scene.state.time,
            self.generation,
            self.playing && !self.resting(),
        );
        show_status_bar(
            ui,
            StatusBarState {
                language: self.prefs.language,
                sim: self.sim_ui_state(),
                time_s: self.scene.state.time,
                dt_s: self.settings.dt,
                speed: self.cadence.speed,
                gpu: self.gpu,
                status: &self.status,
            },
            &mut self.prefs.workspace.mode,
        );
        if self.authoring.animation.open {
            egui::Panel::bottom("animation").show(ui, |ui| self.animation_timeline(ui));
        }
        if self.tools_visible {
            egui::Panel::left("authoring-tools")
                .exact_size(52.)
                .resizable(false)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.authoring_toolbar(ui));
                });
        }
        if !palette_blocked {
            self.dock_tick(&ctx);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                let area = ui.available_rect_before_wrap();
                let may_fold = !self.dock.keep_drawer;
                let panes = layout::arrange_with(ui, area, &mut self.prefs.workspace, may_fold);
                self.authoring.selection.board_rect = None;
                self.authoring.selection.garment_rect = None;
                self.dock.rail = panes.rail;
                self.dock.drawer = panes.inspector;
                self.dock.area = Some(area);
                for (id, rect) in [("garment", panes.garment), ("patterns", panes.patterns)] {
                    let Some(rect) = rect else { continue };
                    ui.painter().rect_filled(rect, 0., ui.visuals().panel_fill);
                    let mut pane = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(id)
                            .max_rect(rect.shrink(2.))
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    pane.set_clip_rect(rect);
                    match id {
                        "garment" => self.garment_view(&mut pane),
                        _ => self.patterns(&mut pane),
                    }
                }
                if let Some(drawer) = panes.inspector {
                    ui.painter()
                        .rect_filled(drawer, 0., ui.visuals().panel_fill);
                    self.dock_drawer(ui, drawer.shrink2(Vec2::new(2., 0.)));
                }
                if let Some(rail) = panes.rail {
                    self.dock_rail(ui, rail, panes.inspector.is_none(), panes.auto_folded);
                }
            });
        if !palette_blocked {
            self.dock_floating(&ctx);
            self.object_browser_window(&ctx);
        }
        self.drive_media3d(&ctx);
        self.home_window(&ctx);
        self.document.dirty |= self.settings != previous_simulation;
        // After the first frame only: the check runs on a thread of its own.
        self.update_frame(&ctx);
        self.prefs_dirty |= self.prefs != previous_preferences;
        if self.prefs_dirty && !ctx.input(|i| i.pointer.any_down()) {
            if !self.prefs_kept
                && let Err(error) =
                    settings::save(&self.output.join(settings::FILE_NAME), &self.prefs)
            {
                self.status = format!("Preferences could not be saved: {error}");
            }
            self.prefs_dirty = false;
        }
        if let Some(perf) = &mut self.perf
            && let Some(mut report) = perf.tick(
                self.scene.state.time,
                ctx.cumulative_frame_nr(),
                self.settings.dt,
                self.metrics.is_some(),
            )
        {
            report["last_delivered_step"] = serde_json::to_value(&self.metrics).unwrap();
            self.playing = false;
            if let Err(e) = std::fs::write(
                self.output.join("ui-perf.json"),
                serde_json::to_string_pretty(&report).unwrap(),
            ) {
                eprintln!("UI performance report: {e}");
            }
        }
        self.document_tick(&ctx);
        self.submit(&ctx, false);
        if self.playing && !self.resting() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        if self.pending {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        self.authoring_smoke_tick();
        if self.smoke {
            let drag_finished = self.drag_test && self.smoke_tick >= 20 && !self.pending;
            if !self.smoke_captured
                && ((self.authoring_smoke.is_none()
                    && !self.drag_test
                    && self.perf.is_none()
                    && self.frames == 8)
                    || self.authoring_smoke.as_ref().is_some_and(|s| s.finished)
                    || drag_finished
                    || (self.authoring_smoke.is_none()
                        && self.perf.is_none()
                        && ((!self.drag_test && self.frames > 110)
                            || (self.drag_test
                                && self.smoke_started.elapsed() > Duration::from_secs(15))))
                    || self.perf.as_ref().is_some_and(|p| p.finished))
            {
                self.smoke_captured = true;
                if self.drag_test {
                    let displacement = self
                        .scene
                        .state
                        .x
                        .iter()
                        .zip(&self.smoke_initial)
                        .map(|(a, b)| a.distance(*b))
                        .fold(0., f64::max);
                    let report = serde_json::json!({"passed":self.smoke_grabbed&&self.smoke_applied&&displacement>1e-5,"pointer_picked_cloth":self.smoke_grabbed,"accepted_step_with_grab":self.smoke_applied,"max_vertex_displacement_m":displacement,"status":self.status,"state_time_s":self.scene.state.time});
                    if let Err(e) = std::fs::write(
                        self.output.join("interaction.json"),
                        serde_json::to_string_pretty(&report).unwrap(),
                    ) {
                        eprintln!("Interaction report: {e}");
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            for event in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    if let Err(e) = image::save_buffer(
                        self.output.join("ui.png"),
                        &pixels,
                        image.size[0] as u32,
                        image.size[1] as u32,
                        image::ColorType::Rgba8,
                    ) {
                        eprintln!("UI capture: {e}");
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            if (self.authoring_smoke.is_none()
                && self.perf.is_none()
                && ((!self.drag_test && self.frames > 120)
                    || (self.drag_test && self.smoke_started.elapsed() > Duration::from_secs(20))))
                || self.perf.as_ref().is_some_and(|p| p.expired())
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        self.sync_native_menu(&ctx, palette_blocked, can_open_palette);
        // Last, once every window and dialog of the frame has reported where it is.
        self.drive_demo(&ctx);
    }
}

#[cfg(test)]
mod command_action_tests {
    use super::*;

    #[test]
    fn simulation_submission_reports_disconnection_without_running_a_solver() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 0 0 -10\nv 1 0 -10\nv 0 1 -10\nf 1 2 3\n").unwrap();
        let project = FittingProject::basic(GarmentKind::Dress, 1, avatar);
        let scene = project.compile().unwrap();
        let initial = serde_json::to_vec(&scene.state).unwrap();
        let work = Work {
            generation: 42,
            scene,
            settings: VbdSettings::default(),
            grab: None,
            gpu: false,
            ctx: egui::Context::default(),
            playing: false,
            once: true,
        };
        let (send, receive) = mpsc::channel();
        queue_work(&send, work).unwrap();
        let received = receive.try_recv().unwrap();
        assert!(received.once);
        assert!(!received.playing);
        assert_eq!(received.generation, 42);
        assert_eq!(serde_json::to_vec(&received.scene.state).unwrap(), initial);
        drop(receive);
        assert_eq!(
            queue_work(&send, received),
            Err("The simulation worker is unavailable".into())
        );
    }

    #[test]
    fn export_reports_early_and_late_io_failures_and_preserves_live_state() {
        let dir = tempfile::tempdir().unwrap();
        let avatar = dir.path().join("avatar.obj");
        std::fs::write(&avatar, "v 0 0 -10\nv 1 0 -10\nv 0 1 -10\nf 1 2 3\n").unwrap();
        let project = FittingProject::basic(GarmentKind::Dress, 1, avatar);
        let mut scene = project.compile().unwrap();
        scene.state.time = 1.25;
        scene.state.v[0] = glam::DVec3::new(0.1, 0.2, 0.3);
        let state_before = serde_json::to_vec(&scene.state).unwrap();
        let project_before = serde_json::to_vec(&project).unwrap();
        let settings = VbdSettings::default();

        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, "keep").unwrap();
        assert!(export_session(&project, &scene, &settings, &blocked).is_err());
        assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "keep");

        let late = dir.path().join("late-failure");
        std::fs::create_dir_all(late.join("fitting-project.json")).unwrap();
        assert!(export_session(&project, &scene, &settings, &late).is_err());

        let valid = dir.path().join("valid");
        export_session(&project, &scene, &settings, &valid).unwrap();
        let restored = FittingProject::load(&valid.join("fitting-project.json")).unwrap();
        assert_eq!(
            serde_json::to_vec(restored.state.as_ref().unwrap()).unwrap(),
            state_before
        );
        assert_eq!(serde_json::to_vec(&scene.state).unwrap(), state_before);
        assert_eq!(serde_json::to_vec(&project).unwrap(), project_before);
    }

    #[test]
    fn startup_window_geometry_fits_and_centers_across_monitors() {
        for macos in [true, false] {
            for (origin, monitor) in [
                ([0., 0.], [1024., 768.]),
                ([0., 0.], [1280., 800.]),
                ([0., 0.], [1440., 900.]),
                ([0., 0.], [1512., 982.]),
                ([1440., 0.], [1728., 1117.]),
                ([0., 0.], [1920., 1080.]),
                ([-2560., 0.], [2560., 1440.]),
                ([0., 0.], [3840., 2160.]),
            ] {
                let titlebar = 28.;
                let (size, pos) = startup_window_geometry(origin, monitor, titlebar, macos);
                assert!(size[0] <= 1500. + 0.01, "{monitor:?} width={}", size[0]);
                assert!(size[1] <= 940. + 0.01, "{monitor:?} height={}", size[1]);
                assert!(pos[0] >= origin[0] - 0.01);
                assert!(pos[1] >= origin[1] - 0.01);
                assert!(pos[0] + size[0] <= origin[0] + monitor[0] + 0.01);
                assert!(pos[1] + size[1] + titlebar <= origin[1] + monitor[1] + 0.01);
                if monitor[0] >= 1280. {
                    let expected_w = (monitor[0] * 0.90).min(1500.);
                    assert!(
                        (size[0] - expected_w).abs() < 1.,
                        "{monitor:?}: {} vs {expected_w}",
                        size[0]
                    );
                }
                let center_x = pos[0] + size[0] * 0.5;
                let monitor_center_x = origin[0] + monitor[0] * 0.5;
                assert!(
                    (center_x - monitor_center_x).abs() < 1.,
                    "not centered on {monitor:?}"
                );
            }
        }
    }

    #[test]
    fn toolbar_and_status_bar_do_not_clip_at_laptop_widths() {
        use rest::SimUiState as S;
        for (language, sim) in i18n::Language::ALL.into_iter().flat_map(|l| {
            [
                S::Empty,
                S::Stale,
                S::Simulating { progress: 0.72 },
                S::Settled,
                S::Paused,
            ]
            .map(move |s| (l, s))
        }) {
            for width in [1040., 1140., 1280., 1360., 1440., 1512.] {
                let ctx = egui::Context::default();
                let mut view_mode = layout::ViewMode::Split;
                let mut toolbar_rects = None;
                let mut status_rects = None;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(width, 720.),
                    )),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    let (tb, _) = show_toolbar(
                        ui,
                        ToolbarState {
                            language,
                            keymap: keymap::KeymapName::Compatible,
                            sim,
                            sew_ready: true,
                            animation: false,
                            undo_available: true,
                            redo_available: true,
                            can_open_palette: true,
                        },
                        |ui, compact| {
                            ui.add(
                                egui::Button::new(if compact {
                                    "A"
                                } else {
                                    i18n::tr(language, "Assistant")
                                })
                                .min_size(Vec2::new(if compact { 28. } else { 96. }, 26.)),
                            )
                        },
                    );
                    let sb = show_status_bar(
                        ui,
                        StatusBarState {
                            language,
                            sim,
                            time_s: 12.34,
                            dt_s: 1. / 120.,
                            speed: Some(0.85),
                            gpu: true,
                            status: "Ready",
                        },
                        &mut view_mode,
                    );
                    egui::CentralPanel::default().show(ui, |_| {});
                    toolbar_rects = Some(tb);
                    status_rects = Some(sb);
                });
                output.textures_delta.clear();
                let tb = toolbar_rects.unwrap();
                let sb = status_rects.unwrap();
                assert!(
                    tb.brand_end_x < tb.assistant.left(),
                    "{language:?} {sim:?} {width}: left={} assistant={:?}",
                    tb.brand_end_x,
                    tb.assistant
                );
                if let Some(search) = tb.search {
                    assert!(
                        tb.brand_end_x < search.left() && search.right() < tb.assistant.left(),
                        "{language:?} {width}: search={search:?} assistant={:?}",
                        tb.assistant
                    );
                }
                for rect in [tb.play, tb.export, tb.assistant] {
                    assert!(rect.left() >= 0. && rect.right() <= width + 0.5);
                    assert!(rect.bottom() <= tb.bottom + 0.5);
                }
                assert!(
                    sb.version.right() <= width + 0.5 && sb.version.left() >= 0.,
                    "{language:?} {width}: version={:?}",
                    sb.version
                );
                assert!(
                    sb.version.height() < 24.,
                    "{language:?} {width}: version wrapped height={}",
                    sb.version.height()
                );
                assert!(sb.version.bottom() <= sb.panel.bottom() + 0.5);
            }
        }
    }
}
