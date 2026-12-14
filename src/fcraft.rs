//! `.fcraft`: a FashionCraft project as a single ZIP file (see `docs/fcraft.md`).
//!
//! The `zip` crate is only the container codec. Every rule a reader relies on (entry names,
//! kinds and sizes, SHA-256 hashes, versions, FashionCraft-only identifiers) is checked here.
//! Writing goes through the loose-JSON save into a private staging folder, so the project's
//! validation and asset copying stay in one place, and is then repacked.
use crate::{
    document,
    fitting::{FittingProject, signature_matches},
    garment::GarmentTemplate,
    model::State,
};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// File extension of a project archive.
pub const EXTENSION: &str = "fcraft";
/// Contents of the first entry, `mimetype`.
pub const MIMETYPE: &str = "application/vnd.fashioncraft+zip";
/// `format` of `manifest.json`.
pub const MANIFEST_FORMAT: &str = "fashioncraft-project";
/// The archive format version this build writes.
pub const FORMAT_VERSION: u32 = 1;
/// The newest `min_reader_version` this build can open.
pub const READER_VERSION: u32 = 1;

/// Largest archive file opened.
pub const MAX_ARCHIVE_BYTES: u64 = 2 << 30;
/// Most entries an archive may hold.
pub const MAX_ENTRIES: usize = 10_000;
/// Largest uncompressed entry.
pub const MAX_ENTRY_BYTES: u64 = 1 << 30;
/// Largest sum of uncompressed entries.
pub const MAX_TOTAL_BYTES: u64 = 2 << 30;
const MAX_MANIFEST_BYTES: u64 = 4 << 20;
const MAX_PROJECT_BYTES: u64 = 64 << 20;
const MAX_CACHE_META_BYTES: u64 = 1 << 20;
const MAX_NAME_BYTES: usize = 255;
const MAX_DEPTH: usize = 8;
/// Longest side of `preview.png`, pixels.
const PREVIEW_SIZE: u32 = 512;

const PROJECT: &str = "project.json";
const MANIFEST: &str = "manifest.json";
const CACHE_META: &str = "cache/state.json";
const CACHE_X: &str = "cache/x.f64";
const CACHE_V: &str = "cache/v.f64";
const CACHE_TRIANGLES: &str = "cache/triangles.u32";
const PREVIEW: &str = "preview.png";
const ASSETS: &str = "assets/";

/// Whether `path` names a project archive (by extension, case-insensitive).
pub fn is_archive_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// `manifest.json`. Readers ignore keys they do not know.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub min_reader_version: u32,
    #[serde(default)]
    pub writer: Writer,
    #[serde(default)]
    pub units: Units,
    #[serde(default)]
    pub axes: Axes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<AvatarRef>,
    /// Every entry but `mimetype` and `manifest.json`, by name.
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Writer {
    pub app: String,
    pub version: String,
}
impl Default for Writer {
    fn default() -> Self {
        Self {
            app: "FashionCraft".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

/// Base units. Fields whose names carry a unit (`*_m`, `*_degrees`, `time_s`) say their own.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Units {
    pub length: String,
    pub mass: String,
    pub time: String,
    pub angle: String,
}
impl Default for Units {
    fn default() -> Self {
        Self {
            length: "m".into(),
            mass: "kg".into(),
            time: "s".into(),
            angle: "deg".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Axes {
    pub board_2d: String,
    pub world_3d: String,
}
impl Default for Axes {
    fn default() -> Self {
        Self {
            board_2d: "material (u, v) in metres; u to the right, v displayed downward".into(),
            world_3d: "right-handed, metres, +y up, gravity along -y, the avatar faces +z".into(),
        }
    }
}

/// Where the avatar is: the embedded `entry`, and a model bundled with the app with the same
/// bytes, if there is one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AvatarRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundled: Option<Bundled>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bundled {
    /// Path below the app's `assets` folder.
    pub id: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub role: String,
    pub bytes: u64,
    pub sha256: String,
}

/// `cache/state.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct CacheMeta {
    mesh_signature: String,
    time_s: f64,
    vertex_count: usize,
    arrays: BTreeMap<String, ArrayRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ArrayRef {
    entry: String,
    dtype: String,
    shape: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
}

/// An opened archive: the project, with its paths pointing at the extracted assets, and what
/// was set aside while opening.
pub struct Opened {
    pub project: FittingProject,
    pub warnings: Vec<String>,
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Writing

/// Writes `project` to `path` as a `.fcraft` archive, replacing it only once complete.
pub fn save(project: &FittingProject, path: &Path) -> Result<(), String> {
    let bytes = pack(project)?;
    document::atomic_write(path, &bytes)
}

/// The `.fcraft` bytes of `project`. Equal projects give equal bytes.
pub fn pack(project: &FittingProject) -> Result<Vec<u8>, String> {
    let staging = document::tempdir().map_err(|e| e.to_string())?;
    let staged = staging.path().join(PROJECT);
    project.save_json(&staged)?;
    let text = fs::read(&staged).map_err(|e| e.to_string())?;
    // Read back as written, before any path is resolved: asset paths are relative to the
    // staging folder (`project.json.assets/…`).
    let mut copy: FittingProject = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
    let state = copy.state.take();
    let signature = copy.mesh_signature.take();
    let staged_prefix = format!("{PROJECT}.assets/");
    for path in copy.file_paths_mut() {
        let text = path
            .to_str()
            .ok_or("An asset path is not valid UTF-8")?
            .replace('\\', "/");
        let rest = text
            .strip_prefix(&staged_prefix)
            .ok_or_else(|| format!("Asset {text} was not copied with the project"))?;
        *path = PathBuf::from(format!("{ASSETS}{rest}"));
    }

    let mut files: Vec<(String, Vec<u8>, &'static str)> = Vec::new();
    files.push((
        PROJECT.into(),
        serde_json::to_vec_pretty(&copy).map_err(|e| e.to_string())?,
        "project",
    ));
    if let (Some(state), Some(signature)) = (state, signature) {
        let garment = copy.template.compile()?;
        let n = state.x.len();
        let triangles: Vec<u8> = garment
            .mesh
            .triangles
            .iter()
            .flat_map(|t| t.vertices)
            .map(|i| u32::try_from(i).map_err(|_| "Mesh too large for a u32 index".to_string()))
            .collect::<Result<Vec<u32>, String>>()?
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        let array = |entry: &str, dtype: &str, rows: usize, unit: Option<&str>| ArrayRef {
            entry: entry.into(),
            dtype: dtype.into(),
            shape: vec![rows, 3],
            unit: unit.map(Into::into),
        };
        let meta = CacheMeta {
            mesh_signature: signature,
            time_s: state.time,
            vertex_count: n,
            arrays: BTreeMap::from([
                ("x".into(), array(CACHE_X, "f64le", n, Some("m"))),
                ("v".into(), array(CACHE_V, "f64le", n, Some("m/s"))),
                (
                    "triangles".into(),
                    array(CACHE_TRIANGLES, "u32le", garment.mesh.triangles.len(), None),
                ),
            ]),
        };
        files.push((
            CACHE_META.into(),
            serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?,
            "cache",
        ));
        files.push((CACHE_X.into(), f64le(&state.x), "cache"));
        files.push((CACHE_V.into(), f64le(&state.v), "cache"));
        files.push((CACHE_TRIANGLES.into(), triangles, "cache-view"));
    }
    let mut assets = Vec::new();
    collect_files(
        &staging.path().join(format!("{PROJECT}.assets")),
        ASSETS.trim_end_matches('/'),
        &mut assets,
    )?;
    assets.sort();
    for (name, path) in assets {
        check_name(&name).map_err(|_| format!("cannot store {name:?} in a .fcraft file"))?;
        let bytes = fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
        files.push((name, bytes, "asset"));
    }
    if let Some(png) = preview_png(&copy.template) {
        files.push((PREVIEW.into(), png, "preview"));
    }

    let avatar = (!copy.avatar_removed).then(|| {
        let entry = copy.avatar_path.to_string_lossy().into_owned();
        let bundled = files
            .iter()
            .find(|(name, ..)| *name == entry)
            .and_then(|(_, bytes, _)| bundled_match(&sha256_hex(bytes)));
        AvatarRef {
            entry: Some(entry),
            bundled,
        }
    });
    let manifest = Manifest {
        format: MANIFEST_FORMAT.into(),
        format_version: FORMAT_VERSION,
        min_reader_version: 1,
        writer: Writer::default(),
        units: Units::default(),
        axes: Axes::default(),
        avatar,
        entries: files
            .iter()
            .map(|(name, bytes, role)| {
                (
                    name.clone(),
                    Entry {
                        role: (*role).into(),
                        bytes: bytes.len() as u64,
                        sha256: sha256_hex(bytes),
                    },
                )
            })
            .collect(),
    };
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    within_reader_limits(&manifest, &files)?;
    write_zip(&manifest, &files)
}

/// Refuses to write what [`open`] would refuse to read, before the previous file is replaced.
pub fn within_reader_limits(
    manifest: &[u8],
    files: &[(String, Vec<u8>, &str)],
) -> Result<(), String> {
    let too_big = |what: &str| {
        format!("{what} is too large for a .fcraft file; save the project as JSON instead")
    };
    if manifest.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(too_big("The archive's manifest"));
    }
    if files.len() + 2 > MAX_ENTRIES {
        return Err(too_big("The number of files"));
    }
    let mut total = (MIMETYPE.len() + manifest.len()) as u64;
    for (name, bytes, role) in files {
        let limit = match *role {
            "project" => MAX_PROJECT_BYTES,
            _ if name == CACHE_META => MAX_CACHE_META_BYTES,
            _ => MAX_ENTRY_BYTES,
        };
        if bytes.len() as u64 > limit {
            return Err(too_big(name));
        }
        total += bytes.len() as u64;
    }
    if total > MAX_TOTAL_BYTES {
        return Err(too_big("The project with its assets"));
    }
    Ok(())
}

fn f64le(points: &[DVec3]) -> Vec<u8> {
    points
        .iter()
        .flat_map(|p| p.to_array())
        .flat_map(f64::to_le_bytes)
        .collect()
}

/// Every regular file below `dir`, as (`prefix/relative name`, path).
fn collect_files(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let kind = item.file_type().map_err(|e| e.to_string())?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| "An asset file name is not valid UTF-8".to_string())?;
        let name = format!("{prefix}/{name}");
        if kind.is_dir() {
            collect_files(&item.path(), &name, out)?;
        } else if kind.is_file() {
            out.push((name, item.path()));
        } else {
            return Err(format!("{name} is not a regular file"));
        }
    }
    Ok(())
}

/// The bundled model with these bytes, if the app ships one. Only the mannequin for now.
fn bundled_match(sha256: &str) -> Option<Bundled> {
    let id = crate::agent_headless::MANNEQUIN;
    let path = crate::agent_headless::assets_dir()?.join(id);
    let bytes = fs::read(path).ok()?;
    (sha256_hex(&bytes) == sha256).then(|| Bundled {
        id: id.into(),
        sha256: sha256.into(),
    })
}

fn write_zip(manifest: &[u8], files: &[(String, Vec<u8>, &str)]) -> Result<Vec<u8>, String> {
    use zip::{CompressionMethod, DateTime, System, write::SimpleFileOptions};
    let options = |stored: bool| {
        SimpleFileOptions::default()
            .compression_method(if stored {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            })
            // No save time: every entry carries the format's earliest date.
            .last_modified_time(DateTime::default())
            .unix_permissions(0o644)
            .system(System::Unix)
            .large_file(false)
    };
    let already_compressed = |name: &str| {
        let lower = name.to_ascii_lowercase();
        [".png", ".jpg", ".jpeg"]
            .iter()
            .any(|ext| lower.ends_with(ext))
    };
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut put = |name: &str, bytes: &[u8], stored: bool| -> Result<(), String> {
        zip.start_file(name, options(stored))
            .map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())
    };
    put("mimetype", MIMETYPE.as_bytes(), true)?;
    put(MANIFEST, manifest, false)?;
    for (name, bytes, _) in files {
        put(name, bytes, already_compressed(name))?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// A thumbnail of the 2D board: every piece's outline where it lies, filled with its fabric's
/// colour. `None` without pieces.
fn preview_png(template: &GarmentTemplate) -> Option<Vec<u8>> {
    let mut shapes = Vec::new();
    for (i, panel) in template.panels.iter().enumerate() {
        let local = match &panel.polygon {
            Some(polygon) => polygon.outer_points().ok()?,
            None => {
                let (w, h) = (panel.pattern.width, panel.pattern.height);
                vec![
                    DVec2::ZERO,
                    DVec2::new(w, 0.),
                    DVec2::new(w, h),
                    DVec2::new(0., h),
                ]
            }
        };
        let outline: Vec<DVec2> = local
            .iter()
            .map(|&uv| crate::authoring::arrange2d::board_point(template, i, uv))
            .collect();
        let color = template
            .fabric_appearance
            .get(&panel.fabric)
            .map(|a| a.color_srgb)
            .unwrap_or([200, 200, 200]);
        if outline.len() >= 3 && outline.iter().all(|p| p.is_finite()) {
            shapes.push((outline, color));
        }
    }
    let points = shapes.iter().flat_map(|(o, _)| o.iter().copied());
    let (lo, hi) = points.fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(p), hi.max(p)),
    );
    let size = hi - lo;
    if shapes.is_empty() || size.x <= 0. || size.y <= 0. {
        return None;
    }
    let margin = 8.;
    let longest = size.x.max(size.y);
    let scale = (f64::from(PREVIEW_SIZE) - 2. * margin) / longest;
    let width = ((size.x * scale + 2. * margin).ceil() as u32).clamp(1, PREVIEW_SIZE);
    let height = ((size.y * scale + 2. * margin).ceil() as u32).clamp(1, PREVIEW_SIZE);
    let mut image = image::RgbImage::from_pixel(width, height, image::Rgb([245, 244, 240]));
    let to_pixel = |p: DVec2| (p - lo) * scale + DVec2::splat(margin);
    for (outline, color) in &shapes {
        let poly: Vec<DVec2> = outline.iter().map(|&p| to_pixel(p)).collect();
        // Even-odd scanline fill at pixel centres.
        for y in 0..height {
            let cy = f64::from(y) + 0.5;
            let mut crossings: Vec<f64> = poly
                .iter()
                .zip(poly.iter().cycle().skip(1))
                .filter(|(a, b)| (a.y <= cy) != (b.y <= cy))
                .map(|(a, b)| a.x + (cy - a.y) / (b.y - a.y) * (b.x - a.x))
                .collect();
            crossings.sort_by(f64::total_cmp);
            for span in crossings.as_chunks::<2>().0 {
                let from = (span[0] - 0.5).ceil().max(0.) as u32;
                let to = ((span[1] - 0.5).floor().min(f64::from(width) - 1.)) as i64;
                for x in i64::from(from)..=to {
                    image.put_pixel(x as u32, y, image::Rgb(*color));
                }
            }
        }
        for (a, b) in poly.iter().zip(poly.iter().cycle().skip(1)) {
            let steps = (*b - *a).abs().max_element().ceil().max(1.) as usize;
            for k in 0..=steps {
                let p = a.lerp(*b, k as f64 / steps as f64);
                let (x, y) = (p.x.floor(), p.y.floor());
                if x >= 0. && y >= 0. && x < f64::from(width) && y < f64::from(height) {
                    image.put_pixel(x as u32, y as u32, image::Rgb([40, 40, 40]));
                }
            }
        }
    }
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        image.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgb8,
    )
    .ok()?;
    Some(png)
}

// ---------------------------------------------------------------------------------------------
// Reading

/// Opens the archive at `path`. Hashes are verified before anything is used; a cache that
/// does not match is dropped with a warning, anything else wrong is an error and nothing of
/// the archive is used.
pub fn open(path: &Path) -> Result<Opened, String> {
    let shown = path.display();
    let damaged = || format!("{shown}: this .fcraft file is damaged or incomplete");
    let length = fs::metadata(path)
        .map_err(|e| format!("{shown}: {e}"))?
        .len();
    if length > MAX_ARCHIVE_BYTES {
        return Err(limits(&shown, "the file is larger than 2 GiB"));
    }
    let mut file = fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let records = central_directory_records(&mut file, length).ok_or_else(damaged)?;
    if records > MAX_ENTRIES {
        return Err(limits(&shown, "it has more than 10 000 entries"));
    }
    let mut zip = zip::ZipArchive::new(file).map_err(|_| damaged())?;
    // The crate keeps one entry per name: fewer entries than records means a repeated name.
    if zip.len() != records {
        return Err(format!("{shown}: the archive repeats an entry name"));
    }
    check_entries(&mut zip, &shown)?;
    check_mimetype(&mut zip, &shown)?;

    let manifest_bytes =
        read_entry(&mut zip, MANIFEST, MAX_MANIFEST_BYTES).map_err(|e| format!("{shown}: {e}"))?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("{shown}: manifest.json is not valid: {e}"))?;
    if manifest.format != MANIFEST_FORMAT {
        return Err(format!(
            "{shown}: this is not a FashionCraft project archive (manifest format {:?})",
            manifest.format
        ));
    }
    if manifest.min_reader_version > READER_VERSION {
        return Err(format!(
            "{shown}: this project needs a newer FashionCraft (archive reader {}). This version \
             reads archive format {READER_VERSION}.",
            manifest.min_reader_version
        ));
    }
    let mut warnings = Vec::new();
    if manifest.format_version > FORMAT_VERSION {
        warnings.push(format!(
            "Written by a newer FashionCraft (archive format {}); what it added may be ignored.",
            manifest.format_version
        ));
    }
    let mut declared = 0u64;
    for (name, entry) in &manifest.entries {
        check_name(name).map_err(|e| format!("{shown}: {e}"))?;
        if entry.bytes > MAX_ENTRY_BYTES {
            return Err(limits(&shown, &format!("{name} is larger than 1 GiB")));
        }
        declared = declared.saturating_add(entry.bytes);
    }
    if declared > MAX_TOTAL_BYTES {
        return Err(limits(&shown, "its entries add up to more than 2 GiB"));
    }

    let project_bytes = read_listed(
        &mut zip,
        &manifest,
        PROJECT,
        &["project"],
        MAX_PROJECT_BYTES,
    )
    .map_err(|e| format!("{shown}: {e}"))?;
    let value: Value = serde_json::from_slice(&project_bytes)
        .map_err(|e| format!("{shown}: project.json is not valid JSON: {e}"))?;
    reject_legacy(&value, "").map_err(|e| format!("{shown}: {e}"))?;
    let mut project: FittingProject = serde_json::from_value(value)
        .map_err(|e| format!("{shown}: project.json is not a FashionCraft project: {e}"))?;
    if project.state.is_some() || project.mesh_signature.is_some() {
        return Err(format!(
            "{shown}: project.json carries a simulation state; in a .fcraft it belongs in cache/"
        ));
    }

    // Every asset is verified, then extracted into a new folder only this user can reach
    // (0700 on Unix, a random name), never a predictable shared path another account could
    // prepare with links.
    let mut builder = tempfile::Builder::new();
    builder.prefix("fashioncraft-open-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let folder = builder
        .tempdir_in(document::temp_dir())
        .map_err(|e| format!("{shown}: cannot create a folder for its assets: {e}"))?
        .keep();
    let asset_names: Vec<String> = manifest
        .entries
        .iter()
        .filter(|(_, e)| e.role == "asset")
        .map(|(name, _)| name.clone())
        .collect();
    for name in &asset_names {
        if !name.starts_with(ASSETS) {
            return Err(format!("{shown}: asset {name} is outside assets/"));
        }
        let bytes = read_listed(&mut zip, &manifest, name, &["asset"], MAX_ENTRY_BYTES)
            .map_err(|e| format!("{shown}: {e}"))?;
        let target = folder.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        document::atomic_write(&target, &bytes)?;
    }
    let avatar_removed = project.avatar_removed;
    for (k, path) in project.file_paths_mut().into_iter().enumerate() {
        let text = path
            .to_str()
            .ok_or_else(|| format!("{shown}: an asset path is not valid UTF-8"))?
            .to_owned();
        check_name(&text).map_err(|e| format!("{shown}: {e}"))?;
        if !text.starts_with(ASSETS) {
            return Err(format!("{shown}: path {text} is outside assets/"));
        }
        let is_avatar = k == 0;
        if asset_names.contains(&text) || (is_avatar && avatar_removed) {
            continue;
        }
        if is_avatar {
            let bundled = manifest
                .avatar
                .as_ref()
                .and_then(|a| a.bundled.as_ref())
                .and_then(bundled_path);
            match bundled {
                Some(found) => *path = found,
                None => warnings.push(format!(
                    "The avatar {text} is not in the archive; choose an avatar to continue."
                )),
            }
            continue;
        }
        return Err(format!(
            "{shown}: {text} is referenced by the project but not in the archive"
        ));
    }
    warnings.extend(project.provenance_warnings());
    let mut project = project.resolved_in(&folder)?;

    match load_cache(&mut zip, &manifest, &project.template) {
        Ok(Some((state, signature))) => {
            project.state = Some(state);
            project.mesh_signature = Some(signature);
        }
        Ok(None) => {}
        Err(reason) => warnings.push(format!(
            "The saved drape was dropped ({reason}); simulate again."
        )),
    }
    if manifest.entries.contains_key(PREVIEW)
        && read_listed(&mut zip, &manifest, PREVIEW, &["preview"], MAX_ENTRY_BYTES).is_err()
    {
        warnings.push("The preview picture is damaged and was ignored.".into());
    }
    Ok(Opened { project, warnings })
}

fn limits(shown: &impl std::fmt::Display, what: &str) -> String {
    format!("{shown}: the archive exceeds FashionCraft's limits ({what})")
}

/// The number of central-directory records the end-of-central-directory record declares.
/// `None` when there is no such record (not a ZIP, or truncated) or it needs ZIP64.
fn central_directory_records(file: &mut fs::File, length: u64) -> Option<usize> {
    const EOCD: usize = 22;
    if length < EOCD as u64 {
        return None;
    }
    let tail_length = length.min((EOCD + u16::MAX as usize) as u64);
    file.seek(SeekFrom::Start(length - tail_length)).ok()?;
    let mut tail = vec![0; tail_length as usize];
    file.read_exact(&mut tail).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let u16_at = |i: usize| u16::from_le_bytes([tail[i], tail[i + 1]]);
    (0..=tail.len() - EOCD)
        .rev()
        .find(|&i| {
            let signature = tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06];
            signature && i + EOCD + usize::from(u16_at(i + 20)) == tail.len()
        })
        .and_then(|i| {
            let u32_at = |k: usize| u32::from_le_bytes(tail[k..k + 4].try_into().unwrap());
            // One disk, the same count however a reader looks it up, and no ZIP64 markers:
            // readers that disagree on these could list different entries.
            let (on_disk, total) = (u16_at(i + 8), u16_at(i + 10));
            let plain = u16_at(i + 4) == 0
                && u16_at(i + 6) == 0
                && on_disk == total
                && total != u16::MAX
                && u32_at(i + 12) != u32::MAX
                && u32_at(i + 16) != u32::MAX;
            plain.then_some(usize::from(total))
        })
}

/// An entry name a reader may use: relative, '/'-separated, without `.`/`..`, backslashes,
/// drive letters, control characters or names Windows cannot create.
pub fn check_name(name: &str) -> Result<(), String> {
    let unsafe_name = || format!("unsafe entry {name:?} in the archive");
    if name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || name.starts_with('/')
        || name
            .chars()
            .any(|c| c == '\\' || c == ':' || c.is_control())
    {
        return Err(unsafe_name());
    }
    let parts: Vec<&str> = name.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return Err(unsafe_name());
    }
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for part in parts {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || RESERVED.contains(&stem.as_str())
        {
            return Err(unsafe_name());
        }
    }
    Ok(())
}

/// Every central-directory entry: a safe, unique name; a regular file or an empty directory;
/// stored or deflated, unencrypted; within the size limits.
fn check_entries<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    shown: &impl std::fmt::Display,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let entry = zip
            .by_index_raw(i)
            .map_err(|_| format!("{shown}: this .fcraft file is damaged or incomplete"))?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| format!("{shown}: an entry name is not valid UTF-8"))?
            .to_owned();
        let directory = name.ends_with('/');
        check_name(name.trim_end_matches('/')).map_err(|e| format!("{shown}: {e}"))?;
        if !seen.insert(name.to_lowercase()) {
            return Err(format!(
                "{shown}: the archive repeats the entry name {name:?}"
            ));
        }
        if entry.encrypted() {
            return Err(format!("{shown}: {name} is encrypted"));
        }
        if !matches!(
            entry.compression(),
            zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
        ) {
            return Err(format!("{shown}: {name} uses an unsupported compression"));
        }
        let kind = entry.unix_mode().map_or(0, |mode| mode & 0o170000);
        let regular = kind == 0 || kind == 0o100000 || (directory && kind == 0o040000);
        if !regular {
            return Err(format!(
                "{shown}: {name} is a link or special file; nothing was extracted"
            ));
        }
        if directory && entry.size() != 0 {
            return Err(format!("{shown}: directory entry {name} has contents"));
        }
        if entry.size() > MAX_ENTRY_BYTES {
            return Err(limits(shown, &format!("{name} is larger than 1 GiB")));
        }
        total = total.saturating_add(entry.size());
        if total > MAX_TOTAL_BYTES {
            return Err(limits(shown, "its entries add up to more than 2 GiB"));
        }
    }
    Ok(())
}

/// The first entry must be `mimetype`, stored, saying [`MIMETYPE`].
fn check_mimetype<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    shown: &impl std::fmt::Display,
) -> Result<(), String> {
    let not_ours = || format!("{shown}: this is not a FashionCraft project archive");
    if zip.is_empty() {
        return Err(not_ours());
    }
    let mut first = zip.by_index(0).map_err(|_| not_ours())?;
    if first.name_raw() != b"mimetype"
        || first.header_start() != 0
        || first.compression() != zip::CompressionMethod::Stored
        || first.size() != MIMETYPE.len() as u64
    {
        return Err(not_ours());
    }
    let mut text = Vec::new();
    (&mut first)
        .take(MIMETYPE.len() as u64 + 1)
        .read_to_end(&mut text)
        .map_err(|_| not_ours())?;
    if text != MIMETYPE.as_bytes() {
        return Err(not_ours());
    }
    Ok(())
}

/// The whole of entry `name`, at most `limit` bytes; decompression stops past the size its
/// header declares, and the CRC is checked.
fn read_entry<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let mut entry = zip
        .by_name(name)
        .map_err(|_| format!("{name} is missing from the archive"))?;
    let size = entry.size();
    if size > limit {
        return Err(format!("{name} is larger than FashionCraft accepts"));
    }
    // Grows as data arrives: a declared size is not trusted for an allocation up front.
    let mut bytes = Vec::with_capacity(size.min(1 << 20) as usize);
    (&mut entry)
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name} is corrupt: {e}"))?;
    if bytes.len() as u64 != size {
        return Err(format!("{name} is corrupt: its length does not match"));
    }
    Ok(bytes)
}

/// Entry `name`, which the manifest must list with one of `roles`, checked against its
/// declared size and SHA-256.
fn read_listed<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    manifest: &Manifest,
    name: &str,
    roles: &[&str],
    limit: u64,
) -> Result<Vec<u8>, String> {
    let entry = manifest
        .entries
        .get(name)
        .filter(|e| roles.contains(&e.role.as_str()))
        .ok_or_else(|| format!("{name} is not listed in the manifest"))?;
    let bytes = read_entry(zip, name, limit.min(entry.bytes))?;
    if bytes.len() as u64 != entry.bytes || sha256_hex(&bytes) != entry.sha256.to_ascii_lowercase()
    {
        return Err(format!(
            "{name} is corrupt: its SHA-256 does not match the manifest"
        ));
    }
    Ok(bytes)
}

/// Whether `tag` is a format identifier of earlier builds or of upstream ClothCraft.
pub fn is_legacy_tag(tag: &str) -> bool {
    let lower = tag.to_ascii_lowercase();
    crate::garment::template::LEGACY_TEMPLATE_FORMATS.contains(&tag)
        || crate::authoring::clipboard::LEGACY_FORMATS.contains(&tag)
        || lower.starts_with("clothcraft")
}

/// Refuses any `format` string in `value` that is a legacy identifier, naming where it is.
fn reject_legacy(value: &Value, at: &str) -> Result<(), String> {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let here = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                if key == "format" && child.as_str().is_some_and(is_legacy_tag) {
                    // The field is named, the value is not echoed.
                    return Err(format!(
                        "this .fcraft file uses a legacy identifier at {here}. \
                         FashionCraft archives must use FashionCraft identifiers."
                    ));
                }
                reject_legacy(child, &here)?;
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                reject_legacy(child, &format!("{at}[{i}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The bundled model `bundled` names, if this app ships one with exactly those bytes.
fn bundled_path(bundled: &Bundled) -> Option<PathBuf> {
    check_name(&bundled.id).ok()?;
    let path = crate::agent_headless::assets_dir()?.join(&bundled.id);
    let bytes = fs::read(&path).ok()?;
    (sha256_hex(&bytes) == bundled.sha256.to_ascii_lowercase()).then_some(path)
}

/// The cached state, when the archive has one that matches `template`. `Err` says why a cache
/// that is there cannot be used.
fn load_cache<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    manifest: &Manifest,
    template: &GarmentTemplate,
) -> Result<Option<(State, String)>, String> {
    if !manifest.entries.contains_key(CACHE_META) {
        return Ok(None);
    }
    let meta = read_listed(zip, manifest, CACHE_META, &["cache"], MAX_CACHE_META_BYTES)?;
    let meta: CacheMeta =
        serde_json::from_slice(&meta).map_err(|e| format!("cache/state.json: {e}"))?;
    let n = meta.vertex_count;
    let mut array = |key: &str| -> Result<Vec<DVec3>, String> {
        let a = meta
            .arrays
            .get(key)
            .ok_or_else(|| format!("no {key} array"))?;
        if a.dtype != "f64le" || a.shape != [n, 3] {
            return Err(format!("{key} is not {n} × 3 float64"));
        }
        let bytes = read_listed(zip, manifest, &a.entry, &["cache"], MAX_ENTRY_BYTES)?;
        if Some(bytes.len()) != n.checked_mul(24) {
            return Err(format!("{} does not hold {n} × 3 float64", a.entry));
        }
        Ok(bytes
            .as_chunks::<24>()
            .0
            .iter()
            .map(|c| {
                let f = |k: usize| f64::from_le_bytes(c[k * 8..k * 8 + 8].try_into().unwrap());
                DVec3::new(f(0), f(1), f(2))
            })
            .collect())
    };
    let x = array("x")?;
    let v = array("v")?;
    if !meta.time_s.is_finite() || x.iter().chain(&v).any(|p| !p.is_finite()) {
        return Err("non-finite values".into());
    }
    let garment = template.compile()?;
    if garment.mesh.uv.len() != n {
        return Err("its vertex count differs from the pattern's mesh".into());
    }
    if !signature_matches(template, &garment, &meta.mesh_signature, false)? {
        return Err("it was made for a different pattern or mesh".into());
    }
    Ok(Some((
        State {
            x,
            v,
            time: meta.time_s,
        },
        meta.mesh_signature,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_names_must_be_safe() {
        for good in ["project.json", "assets/avatar-1.obj", "assets/skins/a.jpg"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "assets/../../x",
            "assets/./x",
            "assets//x",
            "C:/x",
            "assets\\x",
            "assets/con.txt",
            "assets/x.",
            "a/b/c/d/e/f/g/h/i",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn legacy_identifiers_are_found_anywhere() {
        let value = serde_json::json!({
            "template": {"format": "fashioncraft-template", "archive": [
                {"pieces": {"format": "clothcraft-pattern-clipboard"}}
            ]}
        });
        let error = reject_legacy(&value, "").unwrap_err();
        assert!(
            error.contains("template.archive[0].pieces.format"),
            "{error}"
        );
        assert!(reject_legacy(&serde_json::json!({"format": "fashioncraft-template"}), "").is_ok());
    }
}
