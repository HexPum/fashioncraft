//! Taking the garment and its animation out of the editor: OBJ with its options, glTF, the
//! take as PC2 or MDD point caches or as OBJ sequences of the cloth and the avatar, and
//! captures of the 3D view: one PNG, or every frame of the take encoded as a video with
//! ffmpeg when it is installed (otherwise the PNG frames stay).
use super::*;
use fashioncraft::{
    avatar::SurfaceMesh,
    avatar_animation::{self, Take},
};
use glam::DVec3;
use i18n::Language;
use rfd::AsyncFileDialog;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Frames to wait after moving the timeline so the 3D view shows the new frame.
const SETTLE_FRAMES: u8 = 2;
const NO_TAKE: &str = "Record the animation first (Animation › Record)";

struct CaptureTag;

/// A capture of the 3D view in progress: one PNG, or each frame of the take.
struct Capture {
    /// The PNG of a single capture, or the folder of a video's frames.
    target: PathBuf,
    /// Where the video goes once every frame is captured.
    video: Option<PathBuf>,
    frame: usize,
    frames: usize,
    fps: f64,
    wait: u8,
    requested: bool,
    /// The clean view setting to restore afterwards.
    clean_view: bool,
}

#[derive(Default)]
pub(super) struct Media3d {
    capture: Option<Capture>,
    encoding: Option<std::thread::JoinHandle<Result<String, String>>>,
    obj: ObjDialog,
    gltf: GltfDialog,
    fbx: FbxDialog,
    print: PrintDialog,
}

/// The glTF export options, kept between exports.
#[derive(Default)]
struct GltfDialog {
    open: bool,
    /// Join each seam's two edges vertex to vertex.
    weld: bool,
    /// Remesh each piece into grain-aligned quads of this edge, in metres.
    retopology: Option<f64>,
    /// Export the avatar's skeleton and skin the garment to it.
    skin: bool,
    /// Include the avatar and scene objects; `None` until the dialog first opens, when the 3D
    /// view's avatar display decides (as it does for an export without the dialog).
    avatar: Option<bool>,
}

/// The FBX export options, kept between exports.
#[derive(Default)]
struct FbxDialog {
    open: bool,
    /// Join each seam's two edges vertex to vertex.
    weld: bool,
    /// Pair neighbouring triangles into native quads.
    quads: bool,
    /// Remesh each piece into grain-aligned quads of this edge, in metres.
    retopology: Option<f64>,
    /// Export the avatar's skeleton and skin the garment to it.
    skin: bool,
    /// Include the avatar and scene objects; as [`GltfDialog::avatar`].
    avatar: Option<bool>,
}

/// The skeleton a rigged export binds to and the bare body surface its weights come from.
struct ExportSkin {
    rig: fashioncraft::avatar_rig::Rig,
    body: SurfaceMesh,
}

/// What a glTF or FBX export reads from the window: the project, its compiled scene, the
/// recorded take and whether the 3D view shows the avatar.
struct ExportSource<'a> {
    project: &'a FittingProject,
    scene: &'a FittingScene,
    take: Option<&'a Take>,
    avatar_shown: bool,
}

/// The avatar's vertices at each frame of `take`, when the avatar is animated.
fn take_bodies(
    project: &FittingProject,
    take: Option<&Take>,
) -> Result<Option<Vec<Vec<DVec3>>>, String> {
    Ok(match (take, &project.avatar_animation) {
        (Some(take), Some(animation)) => Some(
            avatar_animation::body_frames(project, animation, take.frames.len())?
                .into_iter()
                .map(|b| b.vertices)
                .collect(),
        ),
        _ => None,
    })
}

/// The bind pose of a rigged export: the avatar's skeleton and bare body (without scene
/// objects) posed as the exported garment's first frame, the take's when there is one. Joint
/// pivots and inverse bind matrices are written in this pose, so it must be the pose the garment
/// is exported in.
fn export_skin(project: &FittingProject, with_take: bool) -> Result<ExportSkin, String> {
    if project.avatar_removed {
        return Err(RIGGED_NEEDS_AVATAR.into());
    }
    let rest = SurfaceMesh::load_obj(&project.avatar_path)?;
    let avatar_pose = super::pose_ui::project_pose(project)?;
    let rest_rig = avatar_pose.rig(&rest)?;
    let pose0 = match (with_take, &project.avatar_animation) {
        (true, Some(animation)) => animation.pose_at(0.0),
        _ => avatar_pose.pose.clone(),
    };
    Ok(if pose0.is_empty() {
        ExportSkin {
            rig: rest_rig,
            body: rest,
        }
    } else {
        ExportSkin {
            body: rest_rig.posed(&rest, &pose0),
            rig: rest_rig.in_pose(&pose0),
        }
    })
}

/// A rigged export of a scene without an avatar.
const RIGGED_NEEDS_AVATAR: &str = "A rigged export needs the avatar: add one to the scene, or turn off Rigged to the avatar skeleton";

/// The glTF or GLB export of `source` with `dialog`'s options to `path`; the status line.
fn write_gltf(source: &ExportSource, dialog: &GltfDialog, path: &Path) -> Result<String, String> {
    let take = source.take;
    let skin = dialog
        .skin
        .then(|| export_skin(source.project, take.is_some()))
        .transpose()?;
    let bodies = take_bodies(source.project, take)?;
    let images: Vec<(String, PathBuf)> = source
        .project
        .image_assets
        .iter()
        .map(|a| (a.id.clone(), a.path.clone()))
        .collect();
    // With a take, the avatar keeps these triangles and moves with the frames.
    let scene = fashioncraft::gltf_export::GltfScene {
        template: &source.project.template,
        garment: &source.scene.garment,
        state: &source.scene.state,
        images: &images,
        avatar: dialog
            .avatar
            .unwrap_or(source.avatar_shown)
            .then_some(source.scene.collider.surface.as_ref()),
        take: take.map(|t| (t, bodies)),
    };
    let options = fashioncraft::gltf_export::GltfOptions {
        weld: dialog.weld,
        retopology: dialog.retopology,
        skin: skin.as_ref().map(|s| &s.rig),
        skin_surface: skin.as_ref().map(|s| &s.body),
    };
    fashioncraft::gltf_export::write_with_options(&scene, &options, path)?;
    Ok(exported(path, take.is_some(), skin.is_some()))
}

/// The binary FBX export of `source` with `dialog`'s options to `path`; the status line.
fn write_fbx(source: &ExportSource, dialog: &FbxDialog, path: &Path) -> Result<String, String> {
    let take = source.take;
    let skin = dialog
        .skin
        .then(|| export_skin(source.project, take.is_some()))
        .transpose()?;
    let bodies = take_bodies(source.project, take)?;
    let images: Vec<(String, PathBuf)> = source
        .project
        .image_assets
        .iter()
        .map(|a| (a.id.clone(), a.path.clone()))
        .collect();
    let scene = fashioncraft::fbx_export::FbxScene {
        template: &source.project.template,
        garment: &source.scene.garment,
        state: &source.scene.state,
        images: &images,
        avatar: dialog
            .avatar
            .unwrap_or(source.avatar_shown)
            .then_some(source.scene.collider.surface.as_ref()),
        take: take.map(|t| (t, bodies)),
    };
    let options = fashioncraft::fbx_export::FbxOptions {
        weld: dialog.weld,
        quads: dialog.quads,
        retopology: dialog.retopology,
        skin: skin.as_ref().map(|s| &s.rig),
        skin_surface: skin.as_ref().map(|s| &s.body),
    };
    fashioncraft::fbx_export::write_with_options(&scene, &options, path)?;
    Ok(exported(path, take.is_some(), skin.is_some()))
}

/// The status line of a 3D export to `path`.
fn exported(path: &Path, take: bool, rigged: bool) -> String {
    match (take, rigged) {
        (true, true) => format!(
            "Exported {} rigged, with the take as an animation",
            path.display()
        ),
        (true, false) => format!("Exported {} with the take as an animation", path.display()),
        (false, true) => format!("Exported {} rigged to the avatar skeleton", path.display()),
        (false, false) => format!("Exported {}", path.display()),
    }
}

/// The retopology checkbox and its quad size, as the OBJ export shows them.
fn retopology_row(ui: &mut egui::Ui, ui_lang: Language, retopology: &mut Option<f64>) {
    ui.horizontal(|ui| {
        let mut on = retopology.is_some();
        ui.checkbox(&mut on, i18n::tr(ui_lang, "Retopology"))
            .on_hover_text(i18n::tr(ui_lang, "Each piece remeshed as quads of this size along its grain, lying on the drape; pieces stay apart"));
        let mut mm = retopology.unwrap_or(0.02) * 1000.;
        ui.add_enabled(
            on,
            egui::DragValue::new(&mut mm)
                .range(2.0..=500.0)
                .speed(0.5)
                .suffix(" mm"),
        )
        .on_disabled_hover_text(i18n::tr(ui_lang, "Turn on Retopology first"));
        *retopology = on.then_some(mm / 1000.);
    });
}

/// The weld checkbox, off while retopology keeps the pieces apart.
fn weld_row(ui: &mut egui::Ui, ui_lang: Language, weld: &mut bool, remeshed: bool) {
    ui.add_enabled(
        !remeshed,
        egui::Checkbox::new(weld, i18n::tr(ui_lang, "Weld seams")),
    )
    .on_disabled_hover_text(i18n::tr(ui_lang, "Retopology keeps pieces apart"))
    .on_hover_text(i18n::tr(ui_lang, "Each seam's two edges joined vertex to vertex, so the pieces make one connected mesh; vertices are added where the two sides' meshes differ"));
}

/// The rigging and avatar checkboxes of the glTF and FBX exports.
fn rig_rows(
    ui: &mut egui::Ui,
    ui_lang: Language,
    skin: &mut bool,
    avatar: &mut bool,
    avatar_removed: bool,
) {
    if avatar_removed {
        *skin = false;
    }
    ui.add_enabled(
        !avatar_removed,
        egui::Checkbox::new(skin, i18n::tr(ui_lang, "Rigged to the avatar skeleton")),
    )
    .on_disabled_hover_text(i18n::tr(ui_lang, "Needs an avatar in the scene"))
    .on_hover_text(i18n::tr(ui_lang, "The avatar's skeleton is exported with the garment, and each garment vertex takes its skin weights from the nearest point of the body, bound in the pose of the export's first frame. Weld seams so both sides of a seam share the same weights."));
    ui.checkbox(
        avatar,
        i18n::tr(ui_lang, "Include the avatar and scene objects"),
    );
}

/// The 1:1 pattern print options, kept between saves.
#[derive(Default)]
struct PrintDialog {
    open: bool,
    paper: fashioncraft::garment::print_pdf::Paper,
}

/// The OBJ export options, kept between exports.
#[derive(Default)]
struct ObjDialog {
    open: bool,
    selected_only: bool,
    avatar: bool,
    options: fashioncraft::obj_export::ObjOptions,
    /// Bake colours, fabric textures and prints into one image of this many pixels a side.
    bake: Option<u32>,
}

/// The ffmpeg program, looked for on the path and where Homebrew installs it.
pub(super) fn ffmpeg() -> Option<PathBuf> {
    [
        "ffmpeg",
        "/opt/homebrew/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
    ]
    .into_iter()
    .find(|candidate| {
        Command::new(candidate)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
    .map(PathBuf::from)
}

/// Encode `frames/frame_0000.png`… as an H.264 video.
fn encode(ffmpeg: &Path, frames: &Path, fps: f64, video: &Path) -> Result<String, String> {
    let output = Command::new(ffmpeg)
        .args([
            "-y",
            "-loglevel",
            "error",
            "-framerate",
            &format!("{fps}"),
            "-i",
        ])
        .arg(frames.join("frame_%04d.png"))
        .args([
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(video)
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(format!("Video saved as {}", video.display()))
    } else {
        Err(format!(
            "ffmpeg could not encode the video: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Collapse duplicate extensions appended by native save dialogs (for example
/// `garment.fbx.fbx` -> `garment.fbx` on macOS where `.fbx` has no system UTI).
pub(super) fn dedup_save_extension(path: &Path, allowed: &[&str]) -> PathBuf {
    let is_allowed = |ext: Option<&std::ffi::OsStr>| {
        ext.and_then(|e| e.to_str())
            .is_some_and(|e| allowed.iter().any(|a| e.eq_ignore_ascii_case(a)))
    };
    let mut out = path.to_path_buf();
    while is_allowed(out.extension())
        && let Some(stem) = out.file_stem()
        && is_allowed(Path::new(stem).extension())
    {
        out.set_extension("");
    }
    out
}

impl Atelier {
    pub(super) fn export_point_cache(&mut self) -> Result<(), String> {
        let _ = self.current_take().ok_or(NO_TAKE)?;
        let dialog = AsyncFileDialog::new()
            .add_filter("PC2 point cache", &["pc2"])
            .set_file_name("cloth.pc2");
        self.spawn_save_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["pc2"]);
            let result = atelier
                .current_take()
                .ok_or_else(|| NO_TAKE.to_owned())
                .and_then(|take| {
                    let frames = take.frames.len();
                    take.write_pc2(&path).map(|()| frames)
                });
            atelier.status = match result {
                Ok(frames) => format!("Point cache saved: {frames} frames in {}", path.display()),
                Err(e) => e,
            };
        });
        Ok(())
    }

    /// File › Import › Point cache: a PC2 cache of this garment's mesh becomes the take on the
    /// timeline, played back and exported like a recording.
    pub(super) fn import_point_cache(&mut self) -> Result<(), String> {
        let dialog = AsyncFileDialog::new()
            .set_title(i18n::tr(self.prefs.language, "Import a point cache"))
            .add_filter("PC2 point cache", &["pc2"]);
        self.spawn_pick_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            if let Err(e) = atelier.load_point_cache(&path) {
                atelier.status = e;
            }
        });
        Ok(())
    }

    pub(super) fn export_obj_sequence(&mut self) -> Result<(), String> {
        let _ = self.current_take().ok_or(NO_TAKE)?;
        let dialog = AsyncFileDialog::new()
            .set_title(i18n::tr(self.prefs.language, "Folder for the OBJ sequence"));
        self.spawn_pick_folder(dialog, |atelier, _ctx, dir| {
            let Some(dir) = dir else {
                return;
            };
            if let Err(e) = atelier.write_obj_sequence_to(&dir) {
                atelier.status = e;
            }
        });
        Ok(())
    }

    fn write_obj_sequence_to(&mut self, dir: &Path) -> Result<(), String> {
        let take = self.current_take().ok_or(NO_TAKE)?;
        let frames = take.write_obj_sequence(&self.scene.garment, dir, "cloth")?;
        if let Some(animation) = &self.project.avatar_animation {
            avatar_animation::write_body_sequence(&self.project, animation, frames, dir, "avatar")?;
        }
        self.status = format!(
            "OBJ sequence saved: {frames} frames of the cloth and the avatar in {}",
            dir.display()
        );
        Ok(())
    }

    /// The garment, the avatar and the take when there is one, as glTF or GLB.
    fn export_gltf(&mut self) {
        let dialog = AsyncFileDialog::new()
            .add_filter("glTF binary", &["glb"])
            .add_filter("glTF", &["gltf"])
            .set_file_name("garment.glb");
        self.spawn_save_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["glb", "gltf"]);
            match atelier.export_gltf_to(&path) {
                Ok(()) => atelier.authoring.media3d.gltf.open = false,
                Err(e) => atelier.status = e,
            }
        });
    }

    /// Open the glTF export options.
    pub(super) fn open_gltf_export(&mut self) {
        let shown = self.prefs.garment_display.avatar;
        let dialog = &mut self.authoring.media3d.gltf;
        dialog.open = true;
        dialog.avatar.get_or_insert(shown);
    }

    /// Open the FBX export options.
    pub(super) fn open_fbx_export(&mut self) {
        let shown = self.prefs.garment_display.avatar;
        let dialog = &mut self.authoring.media3d.fbx;
        dialog.open = true;
        dialog.avatar.get_or_insert(shown);
    }

    /// What a glTF or FBX export reads from the window.
    fn export_source(&self) -> ExportSource<'_> {
        ExportSource {
            project: &self.project,
            scene: &self.scene,
            take: self.current_take(),
            avatar_shown: self.prefs.garment_display.avatar,
        }
    }

    /// The glTF export to `path` with the export window's options, without a dialog (agents use
    /// it too). Until the window first opens, the avatar goes with the garment when the 3D view
    /// shows it.
    pub(super) fn export_gltf_to(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.status = write_gltf(&self.export_source(), &self.authoring.media3d.gltf, path)?;
        Ok(())
    }

    pub(super) fn gltf_export_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.gltf.open {
            return;
        }
        let avatar_removed = self.project.avatar_removed;
        let shown = self.prefs.garment_display.avatar;
        let mut open = true;
        let mut export = false;
        let dialog = &mut self.authoring.media3d.gltf;
        egui::Window::new(i18n::tr(ui_lang, "Export glTF"))
            .open(&mut open)
            .resizable(false)
            .default_width(280.)
            .show(ctx, |ui| {
                retopology_row(ui, ui_lang, &mut dialog.retopology);
                weld_row(ui, ui_lang, &mut dialog.weld, dialog.retopology.is_some());
                let avatar = dialog.avatar.get_or_insert(shown);
                rig_rows(ui, ui_lang, &mut dialog.skin, avatar, avatar_removed);
                if ui.button(i18n::tr(ui_lang, "Export…")).clicked() {
                    export = true;
                }
            });
        self.authoring.media3d.gltf.open &= open;
        if export {
            self.export_gltf();
        }
    }

    /// The garment, the avatar when shown, and the take when there is one, as a USDZ package
    /// or a USDA layer.
    pub(super) fn export_usd(&mut self) -> Result<(), String> {
        let dialog = AsyncFileDialog::new()
            .add_filter("USDZ package", &["usdz"])
            .add_filter("USD text layer", &["usda"])
            .set_file_name("garment.usdz");
        self.spawn_save_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            if let Err(e) = atelier.write_usd_to(&path) {
                atelier.status = e;
            }
        });
        Ok(())
    }

    fn write_usd_to(&mut self, path: &Path) -> Result<(), String> {
        let path = dedup_save_extension(path, &["usdz", "usda"]);
        let take = self.current_take();
        let bodies = match (take, &self.project.avatar_animation) {
            (Some(take), Some(animation)) => Some(
                avatar_animation::body_frames(&self.project, animation, take.frames.len())?
                    .into_iter()
                    .map(|b| b.vertices)
                    .collect(),
            ),
            _ => None,
        };
        let avatar = self.scene.collider.surface.as_ref().clone();
        let images: Vec<(String, PathBuf)> = self
            .project
            .image_assets
            .iter()
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        let scene = fashioncraft::usd_export::UsdScene {
            template: &self.project.template,
            garment: &self.scene.garment,
            state: &self.scene.state,
            images: &images,
            avatar: self.prefs.garment_display.avatar.then_some(&avatar),
            take: take.map(|t| (t, bodies)),
        };
        fashioncraft::usd_export::write(&scene, &path)?;
        self.status = format!(
            "Exported {}{}",
            path.display(),
            if take.is_some() {
                " with the take as an animation"
            } else {
                ""
            }
        );
        Ok(())
    }

    /// The garment, the avatar when shown, and the take when there is one (as blend shapes),
    /// as a binary FBX.
    fn export_fbx(&mut self) {
        let dialog = AsyncFileDialog::new()
            .add_filter("FBX", &["fbx"])
            .set_file_name("garment.fbx");
        self.spawn_save_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["fbx"]);
            match atelier.export_fbx_to(&path) {
                Ok(()) => atelier.authoring.media3d.fbx.open = false,
                Err(e) => atelier.status = e,
            }
        });
    }

    /// The FBX export to `path` with the export window's options, without a dialog. Until the
    /// window first opens, the avatar goes with the garment when the 3D view shows it.
    pub(super) fn export_fbx_to(&mut self, path: &std::path::Path) -> Result<(), String> {
        let path = fashioncraft::fbx_export::normalize_fbx_path(path);
        self.status = write_fbx(&self.export_source(), &self.authoring.media3d.fbx, &path)?;
        Ok(())
    }

    pub(super) fn fbx_export_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.fbx.open {
            return;
        }
        let avatar_removed = self.project.avatar_removed;
        let shown = self.prefs.garment_display.avatar;
        let mut open = true;
        let mut export = false;
        let dialog = &mut self.authoring.media3d.fbx;
        egui::Window::new(i18n::tr(ui_lang, "Export FBX"))
            .open(&mut open)
            .resizable(false)
            .default_width(280.)
            .show(ctx, |ui| {
                retopology_row(ui, ui_lang, &mut dialog.retopology);
                let remeshed = dialog.retopology.is_some();
                weld_row(ui, ui_lang, &mut dialog.weld, remeshed);
                ui.add_enabled(!remeshed, egui::Checkbox::new(&mut dialog.quads, i18n::tr(ui_lang, "Quads")))
                    .on_disabled_hover_text(i18n::tr(ui_lang, "Retopology already makes quads"))
                    .on_hover_text(i18n::tr(ui_lang, "Neighbouring triangles joined into quads where they make a flat, convex, nearly rectangular one"));
                let avatar = dialog.avatar.get_or_insert(shown);
                rig_rows(ui, ui_lang, &mut dialog.skin, avatar, avatar_removed);
                if ui.button(i18n::tr(ui_lang, "Export…")).clicked() {
                    export = true;
                }
            });
        self.authoring.media3d.fbx.open &= open;
        if export {
            self.export_fbx();
        }
    }

    /// Save the garment as Alembic: animated over the take when one is recorded, with the
    /// avatar when it is shown.
    pub(super) fn export_alembic(&mut self) -> Result<(), String> {
        let dialog = AsyncFileDialog::new()
            .add_filter("Alembic", &["abc"])
            .set_file_name("garment.abc");
        self.spawn_save_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            if let Err(e) = atelier.write_alembic_to(&path) {
                atelier.status = e;
            }
        });
        Ok(())
    }

    fn write_alembic_to(&mut self, path: &Path) -> Result<(), String> {
        let path = dedup_save_extension(path, &["abc"]);
        let take = self.current_take();
        let bodies = match (take, &self.project.avatar_animation) {
            (Some(take), Some(animation)) => Some(
                avatar_animation::body_frames(&self.project, animation, take.frames.len())?
                    .into_iter()
                    .map(|b| b.vertices)
                    .collect(),
            ),
            _ => None,
        };
        let scene = fashioncraft::abc_export::AbcScene {
            template: &self.project.template,
            garment: &self.scene.garment,
            state: &self.scene.state,
            avatar: self
                .prefs
                .garment_display
                .avatar
                .then_some(self.scene.collider.surface.as_ref()),
            take: take.map(|t| (t, bodies)),
        };
        let summary = fashioncraft::abc_export::write(&scene, &path)?;
        self.status = format!(
            "Alembic saved: {} frames in {}",
            summary.frames,
            path.display()
        );
        Ok(())
    }

    pub(super) fn open_print(&mut self) {
        self.authoring.media3d.print.open = true;
    }

    /// The 1:1 pattern print options: the paper, the instructions page, PDF or SVG, and the
    /// correction for a printer that is a little off.
    pub(super) fn print_window(&mut self, ctx: &egui::Context) {
        use fashioncraft::garment::print_pdf::{CHECK_MAX_MM, CHECK_MIN_MM, Paper};
        if !self.authoring.media3d.print.open {
            return;
        }
        let ui_lang = self.prefs.language;
        let mut open = true;
        let (mut pdf, mut svg, mut check) = (false, false, false);
        let paper = &mut self.authoring.media3d.print.paper;
        let prefs = &mut self.prefs;
        egui::Window::new(i18n::tr(ui_lang, "2D patterns at 1:1"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(380.);
                super::workspace::prop_row(ui, i18n::tr(ui_lang, "Paper"), |ui| {
                    egui::ComboBox::from_id_salt("print.paper")
                        .selected_text(i18n::tr(ui_lang, paper.label()))
                        .show_ui(ui, |ui| {
                            for p in Paper::ALL {
                                ui.selectable_value(paper, p, i18n::tr(ui_lang, p.label()));
                            }
                        });
                });
                ui.small(i18n::tr(
                    ui_lang,
                    match *paper {
                        Paper::Sheet => "Pieces at actual size on one page as large as the pattern, for a plotter or a print shop.",
                        Paper::Projector => "Pieces at actual size in light lines on black, to project onto the cutting table. Zoom until the test square measures 50 mm.",
                        p if p.roll_width_mm().is_some() => "Pieces at actual size in strips down the roll, framed and matched by triangles.",
                        _ => "Pieces at actual size, tiled over framed pages: trim along the frames and tape the pages so the triangles with the same names make diamonds.",
                    },
                ));
                if *paper != Paper::Projector {
                    ui.checkbox(
                        &mut prefs.print_cover,
                        i18n::tr(ui_lang, "Instructions page first, with the test square and the page map"),
                    );
                }
                ui.small(i18n::tr(ui_lang, "Every page has a 50 mm test square. Print at 100 % (actual size), never “fit to page”."));
                ui.horizontal(|ui| {
                    pdf = ui.button(i18n::tr(ui_lang, "Save PDF…")).clicked();
                    svg = ui.button(i18n::tr(ui_lang, "Save SVG (one sheet)…")).clicked();
                });
                ui.add_space(4.);
                egui::CollapsingHeader::new(i18n::tr(ui_lang, "Check the printer"))
                    .id_salt("print.check")
                    .show(ui, |ui| {
                        ui.small(i18n::tr(ui_lang, "If the test square prints a little off at 100 %, print the check page on this paper, measure its 100 mm square and type what you measured. It is kept for this paper."));
                        check = ui.button(i18n::tr(ui_lang, "Save the check page…")).clicked();
                        let key = paper.key().to_owned();
                        let mut measured = prefs
                            .printer_check_mm
                            .get(&key)
                            .copied()
                            .unwrap_or([100.; 2]);
                        let before = measured;
                        for (value, label) in measured
                            .iter_mut()
                            .zip(["Measured across", "Measured down"])
                        {
                            super::workspace::prop_row(ui, i18n::tr(ui_lang, label), |ui| {
                                ui.add(
                                    egui::DragValue::new(value)
                                        .range(CHECK_MIN_MM..=CHECK_MAX_MM)
                                        .speed(0.1)
                                        .fixed_decimals(1)
                                        .suffix(" mm"),
                                );
                            });
                        }
                        if measured != before {
                            prefs.printer_check_mm.insert(key.clone(), measured);
                        }
                        if measured == [100.; 2] {
                            prefs.printer_check_mm.remove(&key);
                            ui.small(i18n::tr(ui_lang, "No correction: the pattern prints as drawn."));
                        } else {
                            ui.small(format!(
                                "{} {:.1} % · {:.1} %",
                                i18n::tr(ui_lang, "Corrected for this printer, across and down:"),
                                100. * 100. / measured[0],
                                100. * 100. / measured[1]
                            ));
                            if ui.button(i18n::tr(ui_lang, "No correction")).clicked() {
                                prefs.printer_check_mm.remove(&key);
                            }
                        }
                    });
            });
        self.authoring.media3d.print.open &= open;
        if pdf {
            self.save_print(true);
        } else if svg {
            self.save_print(false);
        } else if check {
            self.save_printer_check();
        }
    }

    /// The print options for the paper chosen, in the interface language.
    fn print_options(&self) -> fashioncraft::garment::print_pdf::PrintOptions {
        use fashioncraft::garment::print_pdf::{PrintLanguage, PrintOptions};
        let paper = self.authoring.media3d.print.paper;
        PrintOptions {
            paper,
            cover: self.prefs.print_cover,
            measured_check_mm: self
                .prefs
                .printer_check_mm
                .get(paper.key())
                .copied()
                .unwrap_or([100.; 2]),
            // The print's fonts carry Latin text only: the Chinese interface prints in English.
            language: match self.prefs.language {
                i18n::Language::English | i18n::Language::Chinese | i18n::Language::Portuguese => {
                    PrintLanguage::English
                }
                i18n::Language::Spanish => PrintLanguage::Spanish,
            },
            // Print each group's active size (or its base size when none is active).
            size: None,
        }
    }

    /// Save the printer check page for the paper chosen.
    fn save_printer_check(&mut self) {
        let options = self.print_options();
        let (paper, language) = (options.paper, options.language);
        let dialog = AsyncFileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name("printer-check.pdf");
        self.spawn_save_file(dialog, move |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["pdf"]);
            let bytes = fashioncraft::garment::print_pdf::printer_check_pdf(paper, language);
            atelier.status = match std::fs::write(&path, bytes) {
                Ok(()) => format!(
                    "{} {}",
                    i18n::tr(
                        atelier.prefs.language,
                        "Printer check page saved: print it at 100 % and measure its square ·"
                    ),
                    path.display()
                ),
                Err(e) => format!("{}: {e}", path.display()),
            };
        });
    }

    /// Save the patterns at 1:1 as a PDF or a one-sheet SVG.
    fn save_print(&mut self, pdf: bool) {
        let (filter, extension, name) = if pdf {
            ("PDF", "pdf", "patterns-1to1.pdf")
        } else {
            ("SVG", "svg", "patterns-1to1.svg")
        };
        let dialog = AsyncFileDialog::new()
            .add_filter(filter, &[extension])
            .set_file_name(name);
        self.spawn_save_file(dialog, move |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            match atelier.write_print_to(&path, pdf, extension) {
                Ok(()) => atelier.authoring.media3d.print.open = false,
                Err(e) => atelier.status = e,
            }
        });
    }

    fn write_print_to(&mut self, path: &Path, pdf: bool, extension: &str) -> Result<(), String> {
        let path = dedup_save_extension(path, &[extension]);
        let template = &self.project.template;
        let (bytes, pages) = if pdf {
            let (bytes, summary) = fashioncraft::garment::print_pdf::print_pattern_pdf(
                template,
                &self.print_options(),
            )?;
            (bytes, summary.pages)
        } else {
            let svg = fashioncraft::garment::export::print_pattern_svg(template)?;
            (svg.into_bytes(), 1)
        };
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.status = format!(
            "Patterns at 1:1 saved: {} pages in {}",
            pages,
            path.display()
        );
        Ok(())
    }

    /// Open the OBJ export options, for every piece or only the selected ones.
    pub(super) fn open_obj_export(&mut self, selected_only: bool) -> Result<(), String> {
        if selected_only && self.selected_panels().is_empty() {
            return Err("Select the pieces to export first".into());
        }
        let dialog = &mut self.authoring.media3d.obj;
        dialog.open = true;
        dialog.selected_only = selected_only;
        Ok(())
    }

    fn export_obj(&mut self) {
        let dialog = AsyncFileDialog::new()
            .add_filter("OBJ mesh", &["obj"])
            .set_file_name("garment.obj");
        self.spawn_save_file(dialog, |atelier, ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["obj"]);
            match atelier.export_obj_to(ctx, &path) {
                Ok(()) => atelier.authoring.media3d.obj.open = false,
                Err(e) => atelier.status = e,
            }
        });
    }

    /// The OBJ export to `path` with the export window's options, without a dialog (agents use
    /// it too).
    pub(super) fn export_obj_to(
        &mut self,
        ctx: &egui::Context,
        path: &std::path::Path,
    ) -> Result<(), String> {
        let dialog = &self.authoring.media3d.obj;
        let mut options = dialog.options.clone();
        options.pieces = dialog
            .selected_only
            .then(|| self.selected_panels().into_iter().collect());
        let (bake, avatar) = (dialog.bake, dialog.avatar);
        let images: Vec<(String, PathBuf)> = self
            .project
            .image_assets
            .iter()
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        // The fabric textures and the prints, decoded, for baking.
        let atlas = match bake {
            Some(size) => {
                let template = &self.project.template;
                let assets: std::collections::BTreeSet<String> = template
                    .fabric_appearance
                    .values()
                    .filter_map(|a| a.texture.as_ref().map(|t| t.asset_id.clone()))
                    .chain(template.graphics.iter().map(|g| g.asset_id.clone()))
                    .collect();
                let mut decoded = vec![];
                for asset in assets {
                    if let Some(Ok(loaded)) = self.graphic(ctx, &asset) {
                        decoded.push((asset, loaded.image.clone()));
                    }
                }
                let pixels: std::collections::HashMap<String, fashioncraft::bake::Image> = decoded
                    .iter()
                    .map(|(id, image)| {
                        (
                            id.clone(),
                            fashioncraft::bake::Image {
                                size: image.size,
                                rgba: &image.rgba,
                            },
                        )
                    })
                    .collect();
                Some(fashioncraft::bake::bake(
                    &self.project.template,
                    &self.scene.garment,
                    &pixels,
                    size,
                )?)
            }
            None => None,
        };
        let scene = fashioncraft::obj_export::ObjScene {
            template: &self.project.template,
            garment: &self.scene.garment,
            state: &self.scene.state,
            images: &images,
            avatar: avatar.then_some(self.scene.collider.surface.as_ref()),
            atlas: atlas.as_ref(),
        };
        let summary = fashioncraft::obj_export::write(&scene, &options, path)?;
        self.status = format!(
            "Exported {}: {} vertices, {} faces, {} textures",
            path.display(),
            summary.vertices,
            summary.faces,
            summary.textures
        );
        Ok(())
    }

    pub(super) fn obj_export_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.obj.open {
            return;
        }
        let mut open = true;
        let mut export = false;
        let dialog = &mut self.authoring.media3d.obj;
        egui::Window::new(if dialog.selected_only {
            i18n::tr(ui_lang, "Export OBJ (selected)")
        } else {
            i18n::tr(ui_lang, "Export OBJ")
        })
        .open(&mut open)
        .resizable(false)
        .default_width(280.)
        .show(ctx, |ui| {
            let o = &mut dialog.options;
            ui.checkbox(&mut o.thick, i18n::tr(ui_lang, "Thick"))
                .on_hover_text(i18n::tr(ui_lang, "Both faces of the cloth, apart by the fabric's look thickness (1 mm without one), joined by a rim"));
            ui.checkbox(&mut o.unified_uv, i18n::tr(ui_lang, "Unified UV"))
                .on_hover_text(i18n::tr(ui_lang, "Pack every piece into the unit square of texture space; fabric textures are left out"));
            ui.horizontal(|ui| {
                let mut baking = dialog.bake.is_some();
                if ui
                    .checkbox(&mut baking, i18n::tr(ui_lang, "Bake the look"))
                    .on_hover_text(i18n::tr(
                        ui_lang,
                        "Colours, fabric textures and prints painted into one image, with every piece packed into it",
                    ))
                    .changed()
                {
                    dialog.bake = baking.then_some(2048);
                }
                if let Some(size) = &mut dialog.bake {
                    egui::ComboBox::from_id_salt("obj.bake")
                        .selected_text(format!("{size} px"))
                        .show_ui(ui, |ui| {
                            for s in [1024u32, 2048, 4096] {
                                ui.selectable_value(size, s, format!("{s} px"));
                            }
                        });
                }
            });
            ui.horizontal(|ui| {
                let mut on = o.retopology.is_some();
                ui.checkbox(&mut on, i18n::tr(ui_lang, "Retopology"))
                    .on_hover_text(i18n::tr(ui_lang, "Each piece remeshed as quads of this size along its grain, lying on the drape; pieces stay apart"));
                let mut mm = o.retopology.unwrap_or(0.02) * 1000.;
                ui.add_enabled(
                    on,
                    egui::DragValue::new(&mut mm).range(2.0..=500.0).speed(0.5).suffix(" mm"),
                )
.on_disabled_hover_text(i18n::tr(ui_lang, "Turn on Retopology first"));
                o.retopology = on.then_some(mm / 1000.);
            });
            let remeshed = o.retopology.is_some();
            ui.add_enabled(!remeshed, egui::Checkbox::new(&mut o.weld, i18n::tr(ui_lang, "Weld seams")))
.on_disabled_hover_text(i18n::tr(ui_lang, "Retopology keeps pieces apart"))
                .on_hover_text(i18n::tr(ui_lang, "Each seam's two edges joined vertex to vertex, so the pieces make one connected mesh; vertices are added where the two sides' meshes differ"));
            // Welded pieces share vertices: they stay in one object.
            let welded = o.weld && !remeshed;
            if welded {
                o.per_piece = false;
            }
            ui.add_enabled(!welded, egui::Checkbox::new(&mut o.per_piece, i18n::tr(ui_lang, "One object per piece")))
.on_disabled_hover_text(i18n::tr(ui_lang, "Welded pieces share vertices: they stay in one object"));
            ui.add_enabled(!remeshed, egui::Checkbox::new(&mut o.quads, i18n::tr(ui_lang, "Quads")))
.on_disabled_hover_text(i18n::tr(ui_lang, "Retopology already makes quads"))
                .on_hover_text(i18n::tr(ui_lang, "Neighbouring triangles joined into quads where they make a flat, convex, nearly rectangular one"));
            ui.checkbox(&mut dialog.avatar, i18n::tr(ui_lang, "Include the avatar and scene objects"));
            super::workspace::prop_row(ui, i18n::tr(ui_lang, "Units"), |ui| {
                egui::ComboBox::from_id_salt("obj.units")
                    .selected_text(o.units.label())
                    .show_ui(ui, |ui| {
                        for u in fashioncraft::obj_export::Units::ALL {
                            ui.selectable_value(&mut o.units, u, u.label());
                        }
                    });
                ui.checkbox(&mut o.z_up, i18n::tr(ui_lang, "Z up"));
            });
            ui.small(i18n::tr(
                ui_lang,
                if o.weld && o.retopology.is_none() {
                    "Pieces share their vertices along welded seams."
                } else {
                    "Pieces stay split along seams."
                },
            ));
            if ui.button(i18n::tr(ui_lang, "Export…")).clicked() {
                export = true;
            }
        });
        self.authoring.media3d.obj.open &= open;
        if export {
            self.export_obj();
        }
    }

    pub(super) fn export_mdd(&mut self, z_up: bool) -> Result<(), String> {
        let _ = self.current_take().ok_or(NO_TAKE)?;
        let dialog = AsyncFileDialog::new()
            .add_filter("MDD point cache", &["mdd"])
            .set_file_name("cloth.mdd");
        self.spawn_save_file(dialog, move |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["mdd"]);
            let result = atelier
                .current_take()
                .ok_or_else(|| NO_TAKE.to_owned())
                .and_then(|take| {
                    let frames = take.frames.len();
                    take.write_mdd(&path, z_up).map(|()| frames)
                });
            atelier.status = match result {
                Ok(frames) => format!("MDD cache saved: {frames} frames in {}", path.display()),
                Err(e) => e,
            };
        });
        Ok(())
    }

    /// Save the 3D view as a PNG, as it is on screen.
    pub(super) fn capture_view3d(&mut self) -> Result<(), String> {
        let dialog = AsyncFileDialog::new()
            .add_filter("PNG image", &["png"])
            .set_file_name("view.png");
        self.spawn_save_file(dialog, |atelier, _ctx, path| {
            let Some(path) = path else {
                return;
            };
            let path = dedup_save_extension(&path, &["png"]);
            atelier.begin_capture(path, None, 1, 30.);
        });
        Ok(())
    }

    /// Capture every frame of the take from the 3D view and encode them as a video.
    pub(super) fn capture_video(&mut self) -> Result<(), String> {
        let _ = self.current_take().ok_or(NO_TAKE)?;
        let dialog = AsyncFileDialog::new()
            .add_filter("MP4 video", &["mp4"])
            .set_file_name("take.mp4");
        self.spawn_save_file(dialog, |atelier, _ctx, video| {
            let Some(video) = video else {
                return;
            };
            let Some(take) = atelier.current_take() else {
                atelier.status = NO_TAKE.into();
                return;
            };
            let (frames, fps) = (take.frames.len(), take.fps);
            let video = dedup_save_extension(&video, &["mp4"]);
            let stem = video
                .file_stem()
                .map_or("take".into(), |s| s.to_string_lossy().into_owned());
            let dir = video.with_file_name(format!("{stem}_frames"));
            if let Err(e) = std::fs::create_dir_all(&dir) {
                atelier.status = e.to_string();
                return;
            }
            atelier.authoring.animation.open = true;
            atelier.playing = false;
            atelier.stop_animation_preview();
            atelier.seek_animation(0.);
            atelier.begin_capture(dir, Some(video), frames, fps);
        });
        Ok(())
    }

    fn begin_capture(&mut self, target: PathBuf, video: Option<PathBuf>, frames: usize, fps: f64) {
        let ui_lang = self.prefs.language;
        self.authoring.media3d.capture = Some(Capture {
            target,
            video,
            frame: 0,
            frames,
            fps,
            wait: SETTLE_FRAMES,
            requested: false,
            clean_view: self.clean_view,
        });
        // Captures show the garment and avatar without selection and inspection marks.
        self.clean_view = true;
        self.status = i18n::tr(ui_lang, "Capturing the 3D view…").into();
    }

    fn end_capture(&mut self, status: String) {
        if let Some(capture) = self.authoring.media3d.capture.take() {
            self.clean_view = capture.clean_view;
        }
        self.status = status;
    }

    /// Run a capture in progress and collect a finished video. Call once per frame after the
    /// views are painted.
    pub(super) fn drive_media3d(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if self
            .authoring
            .media3d
            .encoding
            .as_ref()
            .is_some_and(|h| h.is_finished())
        {
            let done = self.authoring.media3d.encoding.take().unwrap().join();
            self.status = match done {
                Ok(Ok(message)) | Ok(Err(message)) => message,
                Err(_) => i18n::tr(ui_lang, "The video encoder stopped unexpectedly").into(),
            };
        }
        let Some(capture) = self.authoring.media3d.capture.as_mut() else {
            return;
        };
        ctx.request_repaint();
        if capture.wait > 0 {
            capture.wait -= 1;
            return;
        }
        if !capture.requested {
            capture.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                CaptureTag,
            )));
            return;
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Screenshot {
                    user_data, image, ..
                } if user_data
                    .data
                    .as_ref()
                    .is_some_and(|d| d.downcast_ref::<CaptureTag>().is_some()) =>
                {
                    Some(image.clone())
                }
                _ => None,
            })
        });
        let Some(image) = shot else {
            return;
        };
        let pixels_per_point = ctx.pixels_per_point();
        let Some(rect) = self
            .authoring
            .selection
            .garment_rect
            .and_then(|r| super::board_media::capture_rect(r, image.size, pixels_per_point))
        else {
            self.end_capture(
                i18n::tr(ui_lang, "Capture stopped: the 3D view is not on screen").into(),
            );
            return;
        };
        let view = image.region(&rect, Some(pixels_per_point));
        let pixels: Vec<u8> = view.pixels.iter().flat_map(|p| p.to_array()).collect();
        let capture = self.authoring.media3d.capture.as_mut().unwrap();
        let path = match capture.video {
            Some(_) => capture
                .target
                .join(format!("frame_{:04}.png", capture.frame)),
            None => capture.target.clone(),
        };
        if let Err(e) = image::save_buffer(
            &path,
            &pixels,
            view.size[0] as u32,
            view.size[1] as u32,
            image::ColorType::Rgba8,
        ) {
            self.end_capture(i18n::trf!("Capture could not be saved: {}", e));
            return;
        }
        capture.frame += 1;
        if capture.frame < capture.frames {
            let time = capture.frame as f64 / capture.fps;
            capture.wait = SETTLE_FRAMES;
            capture.requested = false;
            self.status = format!(
                "Capturing the take… frame {} of {}",
                capture.frame + 1,
                capture.frames
            );
            self.seek_animation(time);
            return;
        }
        let (dir, video, fps) = (capture.target.clone(), capture.video.clone(), capture.fps);
        let Some(video) = video else {
            self.end_capture(i18n::trf!(
                "3D view saved as {} ({} × {} px)",
                dir.display(),
                view.size[0],
                view.size[1]
            ));
            return;
        };
        match ffmpeg() {
            Some(program) => {
                self.authoring.media3d.encoding = Some(std::thread::spawn(move || {
                    encode(&program, &dir, fps, &video)
                }));
                self.end_capture(i18n::tr(ui_lang, "Encoding the video…").into());
            }
            None => self.end_capture(i18n::trf!(
                "Frames saved in {}; install ffmpeg to have them encoded as a video",
                dir.display()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fashioncraft::{
        avatar_animation::{AvatarAnimation, PoseKey},
        avatar_rig::{Pose, Rig},
        fitting::AvatarPose,
        garment::presets::GarmentKind,
    };

    /// A t-shirt on the mannequin, posed with the left arm out and the right elbow bent.
    fn posed_project() -> (FittingProject, FittingScene) {
        let mannequin =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/makehuman/mannequin.obj");
        let mut project = FittingProject::basic(GarmentKind::Tshirt, 1, mannequin);
        let mut pose = AvatarPose::from_sidecar(&project.avatar_path).unwrap();
        pose.pose = Pose(
            [
                ("upper_arm.L".into(), [0., 0., 12.]),
                ("forearm.R".into(), [0., 20., 0.]),
            ]
            .into(),
        );
        project.avatar_pose = Some(pose);
        let scene = project.compile().unwrap();
        (project, scene)
    }

    /// The rig at rest and the same rig in `pose`.
    fn rigs(project: &FittingProject, pose: &Pose) -> (Rig, Rig) {
        let rest = SurfaceMesh::load_obj(&project.avatar_path).unwrap();
        let rig = project.avatar_pose.as_ref().unwrap().rig(&rest).unwrap();
        let posed = rig.in_pose(pose);
        (rig, posed)
    }

    fn out_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fashioncraft-rigged-export-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The JSON and BIN chunks of a GLB file.
    fn glb(path: &Path) -> (serde_json::Value, Vec<u8>) {
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let json_len = word(12);
        let json = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
        let at = 20 + json_len;
        (json, bytes[at + 8..at + 8 + word(at)].to_vec())
    }

    /// The bytes of every JOINTS_n and WEIGHTS_n accessor of the garment mesh (mesh 0).
    fn garment_skin(json: &serde_json::Value, bin: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut out = vec![];
        for (p, prim) in json["meshes"][0]["primitives"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            for (name, idx) in prim["attributes"].as_object().unwrap() {
                if !(name.starts_with("JOINTS_") || name.starts_with("WEIGHTS_")) {
                    continue;
                }
                let acc = &json["accessors"][idx.as_u64().unwrap() as usize];
                let view = &json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
                let start = view["byteOffset"].as_u64().unwrap_or(0) as usize
                    + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
                let len = view["byteLength"].as_u64().unwrap() as usize;
                out.push((format!("{p}/{name}"), bin[start..start + len].to_vec()));
            }
        }
        out.sort();
        out
    }

    /// Joint `i`'s translation in the exported skin.
    fn joint_translation(json: &serde_json::Value, i: usize) -> DVec3 {
        let node = json["skins"][0]["joints"][i].as_u64().unwrap() as usize;
        let t = json["nodes"][node]["translation"].as_array().unwrap();
        DVec3::new(
            t[0].as_f64().unwrap(),
            t[1].as_f64().unwrap(),
            t[2].as_f64().unwrap(),
        )
    }

    /// How often `needle` occurs in `bytes`.
    fn occurrences(bytes: &[u8], needle: &[u8]) -> usize {
        bytes.windows(needle.len()).filter(|w| *w == needle).count()
    }

    /// Rigged and welded glTF and FBX exports of a posed fitting bind the skeleton in the pose
    /// the garment is draped in, and the garment takes the same weights with or without the
    /// avatar in the file.
    #[test]
    fn rigged_exports_of_a_posed_fitting_bind_in_its_pose() {
        let (project, scene) = posed_project();
        let pose = project.avatar_pose.as_ref().unwrap().pose.clone();
        let (rest_rig, posed_rig) = rigs(&project, &pose);
        let bind = posed_rig.bind_transforms();
        let hand = posed_rig.bone("hand.L").unwrap();
        assert!(
            posed_rig.bones[hand]
                .head
                .distance(rest_rig.bones[hand].head)
                > 0.02,
            "the pose moves the left hand"
        );
        let source = ExportSource {
            project: &project,
            scene: &scene,
            take: None,
            avatar_shown: true,
        };
        let dir = out_dir("posed");
        let mut skins = vec![];
        for with_avatar in [true, false] {
            let gltf = GltfDialog {
                weld: true,
                skin: true,
                avatar: Some(with_avatar),
                ..Default::default()
            };
            let path = dir.join(format!("garment-{with_avatar}.glb"));
            let status = write_gltf(&source, &gltf, &path).unwrap();
            assert!(
                status.ends_with("rigged to the avatar skeleton"),
                "{status}"
            );
            let (json, bin) = glb(&path);
            assert_eq!(
                json["meshes"].as_array().unwrap().len(),
                if with_avatar { 2 } else { 1 }
            );
            assert_eq!(
                json["skins"][0]["joints"].as_array().unwrap().len(),
                posed_rig.bones.len()
            );
            for (i, b) in bind.iter().enumerate() {
                assert!(
                    joint_translation(&json, i).distance(b.local_translation) < 1e-5,
                    "joint {i} is not at its posed pivot"
                );
            }
            let skin = garment_skin(&json, &bin);
            assert!(skin.iter().any(|(n, _)| n.ends_with("WEIGHTS_0")));
            skins.push(skin);

            let fbx = FbxDialog {
                weld: true,
                skin: true,
                avatar: Some(with_avatar),
                ..Default::default()
            };
            let path = dir.join(format!("garment-{with_avatar}.fbx"));
            let status = write_fbx(&source, &fbx, &path).unwrap();
            assert!(
                status.ends_with("rigged to the avatar skeleton"),
                "{status}"
            );
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(b"Kaydara FBX Binary  \0"));
            assert!(
                occurrences(&bytes, b"BindPose") > 0,
                "the FBX has a bind pose"
            );
            assert!(
                occurrences(&bytes, b"\0\x01NodeAttribute") >= posed_rig.bones.len(),
                "every bone has a LimbNode attribute"
            );
            assert_eq!(
                occurrences(&bytes, b"avatar\0\x01Model"),
                usize::from(with_avatar)
            );
        }
        assert_eq!(
            skins[0], skins[1],
            "the avatar changes the garment's weights"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With a take, the bind pose is the animation's first frame, not the stored pose.
    #[test]
    fn a_takes_rigged_export_binds_in_its_first_frame() {
        let (mut project, scene) = posed_project();
        let first = Pose([("upper_arm.R".into(), [0., 0., -15.])].into());
        project.avatar_animation = Some(AvatarAnimation {
            keys: vec![
                PoseKey {
                    time_s: 0.,
                    pose: first.clone(),
                },
                PoseKey {
                    time_s: 0.1,
                    pose: Pose::default(),
                },
            ],
            ..Default::default()
        });
        let frame: Vec<[f32; 3]> = scene
            .state
            .x
            .iter()
            .map(|p| p.as_vec3().to_array())
            .collect();
        let take = Take {
            fps: 30.,
            frames: vec![frame; 4],
        };
        let skin = export_skin(&project, true).unwrap();
        let (_, expected) = rigs(&project, &first);
        for (a, b) in skin.rig.bones.iter().zip(&expected.bones) {
            assert!(a.head.distance(b.head) < 1e-12 && a.tail.distance(b.tail) < 1e-12);
        }
        let stored = &project.avatar_pose.as_ref().unwrap().pose;
        let (_, stored_rig) = rigs(&project, stored);
        let hand = expected.bone("hand.R").unwrap();
        assert!(
            skin.rig.bones[hand]
                .head
                .distance(stored_rig.bones[hand].head)
                > 0.01
        );

        let source = ExportSource {
            project: &project,
            scene: &scene,
            take: Some(&take),
            avatar_shown: false,
        };
        let dir = out_dir("take");
        let dialog = GltfDialog {
            weld: true,
            skin: true,
            avatar: Some(true),
            ..Default::default()
        };
        let path = dir.join("take.glb");
        let status = write_gltf(&source, &dialog, &path).unwrap();
        assert!(status.contains("rigged, with the take"), "{status}");
        let (json, _) = glb(&path);
        let bind = expected.bind_transforms();
        for (i, b) in bind.iter().enumerate() {
            assert!(joint_translation(&json, i).distance(b.local_translation) < 1e-5);
        }
        let fbx = FbxDialog {
            weld: true,
            skin: true,
            avatar: Some(false),
            ..Default::default()
        };
        write_fbx(&source, &fbx, &dir.join("take.fbx")).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Without an avatar a rigged export is refused; unrigged exports go on, and an export
    /// before the window opens follows the 3D view's avatar display.
    #[test]
    fn a_rigged_export_needs_the_avatar() {
        let (mut project, _) = posed_project();
        project.avatar_removed = true;
        project.avatar_pose = None;
        let scene = project.compile().unwrap();
        let source = ExportSource {
            project: &project,
            scene: &scene,
            take: None,
            avatar_shown: false,
        };
        let dir = out_dir("removed");
        let rigged = GltfDialog {
            skin: true,
            ..Default::default()
        };
        assert_eq!(
            write_gltf(&source, &rigged, &dir.join("a.glb")),
            Err(RIGGED_NEEDS_AVATAR.to_owned())
        );
        let rigged = FbxDialog {
            skin: true,
            ..Default::default()
        };
        assert_eq!(
            write_fbx(&source, &rigged, &dir.join("a.fbx")),
            Err(RIGGED_NEEDS_AVATAR.to_owned())
        );
        let path = dir.join("plain.glb");
        write_gltf(&source, &GltfDialog::default(), &path).unwrap();
        let (json, _) = glb(&path);
        assert_eq!(json["meshes"].as_array().unwrap().len(), 1);
        assert!(json.get("skins").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dedup_save_extension_collapses_duplicate_save_panel_suffixes() {
        assert_eq!(
            dedup_save_extension(Path::new("/tmp/qa027.fbx.fbx"), &["fbx"]),
            PathBuf::from("/tmp/qa027.fbx")
        );
        assert_eq!(
            dedup_save_extension(Path::new("/tmp/qa027.FBX.fbx"), &["fbx"]),
            PathBuf::from("/tmp/qa027.FBX")
        );
        assert_eq!(
            dedup_save_extension(Path::new("/tmp/my.coat.v2.fbx"), &["fbx"]),
            PathBuf::from("/tmp/my.coat.v2.fbx")
        );
        assert_eq!(
            dedup_save_extension(Path::new("/tmp/look.glb.gltf"), &["glb", "gltf"]),
            PathBuf::from("/tmp/look.glb")
        );
        assert_eq!(
            dedup_save_extension(Path::new("/tmp/pattern.pdf.pdf"), &["pdf"]),
            PathBuf::from("/tmp/pattern.pdf")
        );
    }
}
