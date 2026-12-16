//! `.fcraft` archives and FashionCraft-only identifiers (docs/fcraft.md). CPU only.
use fashioncraft::{
    fcraft::{self, sha256_hex},
    fitting::{self, FittingProject},
    garment::{
        GarmentTemplate,
        template::{FabricProvenance, LEGACY_TEMPLATE_FORMATS, TEMPLATE_FORMAT},
    },
};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

/// A small closed box, the avatar of these tests: no bytes of anyone's files.
const BOX_OBJ: &str = "v -0.15 0.95 -0.1\nv 0.15 0.95 -0.1\nv 0.15 1.45 -0.1\nv -0.15 1.45 -0.1\n\
v -0.15 0.95 0.1\nv 0.15 0.95 0.1\nv 0.15 1.45 0.1\nv -0.15 1.45 0.1\n\
f 1 3 2\nf 1 4 3\nf 5 6 7\nf 5 7 8\nf 1 2 6\nf 1 6 5\nf 4 8 7\nf 4 7 3\nf 1 5 8\nf 1 8 4\nf 2 3 7\nf 2 7 6\n";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn avatar_in(dir: &Path) -> PathBuf {
    let path = dir.join("box.obj");
    fs::write(&path, BOX_OBJ).unwrap();
    path
}

/// A project with a cached state whose positions and velocities use every bit of a float64.
fn project_with_state(dir: &Path) -> FittingProject {
    let mut p = FittingProject::basic(
        fashioncraft::garment::presets::GarmentKind::Tshirt,
        0,
        avatar_in(dir),
    );
    p.template = GarmentTemplate::two_panel_demo();
    let mut state = p.compile().unwrap().state;
    for (k, (x, v)) in state.x.iter_mut().zip(&mut state.v).enumerate() {
        let wobble = (k as f64 * 0.618_033_988_749_894_9).sin() * 1e-3;
        x.x += wobble / 3.;
        x.z += std::f64::consts::PI * 1e-5 * wobble;
        v.y = -wobble / 7.;
    }
    state.time = 0.1 + 0.2;
    p.state = Some(state);
    p.simulation = Some(fashioncraft::vbd::VbdSettings {
        iterations: 27,
        dt: 1. / 120.,
        ..Default::default()
    });
    p.template.fabrics[0].provenance = Some(FabricProvenance::Custom);
    p
}

/// Every entry of a ZIP, in order.
fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut file = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().to_owned(), data)
        })
        .collect()
}

/// A ZIP of `entries`, `mimetype` stored and the rest deflated.
fn build(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    use zip::{CompressionMethod, write::SimpleFileOptions};
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        let method = if name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        zip.start_file(
            name.as_str(),
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Recomputes the manifest's sizes and hashes from the entries, as a writer would.
fn rehash(entries: &mut [(String, Vec<u8>)]) {
    let sums: Vec<(String, u64, String)> = entries
        .iter()
        .map(|(n, d)| (n.clone(), d.len() as u64, sha256_hex(d)))
        .collect();
    let manifest = entries
        .iter_mut()
        .find(|(n, _)| n == "manifest.json")
        .unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&manifest.1).unwrap();
    for (name, bytes, sha) in sums {
        if let Some(entry) = value["entries"].get_mut(&name) {
            entry["bytes"] = bytes.into();
            entry["sha256"] = sha.into();
        }
    }
    manifest.1 = serde_json::to_vec_pretty(&value).unwrap();
}

fn edit_json(
    entries: &mut [(String, Vec<u8>)],
    name: &str,
    edit: impl FnOnce(&mut serde_json::Value),
) {
    let entry = entries.iter_mut().find(|(n, _)| n == name).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&entry.1).unwrap();
    edit(&mut value);
    entry.1 = serde_json::to_vec_pretty(&value).unwrap();
}

fn open_bytes(dir: &Path, bytes: &[u8]) -> Result<fcraft::Opened, String> {
    let path = dir.join("edited.fcraft");
    fs::write(&path, bytes).unwrap();
    open_archive(&path)
}

/// Where these tests' archives extract: inside the test's own temporary folder, never the
/// user's data folder.
fn extraction_root(path: &Path) -> PathBuf {
    path.parent().unwrap().join("opened")
}

/// [`fcraft::open`], below [`extraction_root`]. The folder's lock goes with the project, so
/// it is released before the test's temporary folder is removed.
fn open_archive(path: &Path) -> Result<fcraft::Opened, String> {
    fcraft::open_in(path, &extraction_root(path))
}

/// [`FittingProject::load_with_warnings`], with archives opened by [`open_archive`].
fn load_with_warnings(path: &Path) -> Result<(FittingProject, Vec<String>), String> {
    if fcraft::is_archive_path(path) {
        open_archive(path).map(|o| (o.project, o.warnings))
    } else {
        FittingProject::load_with_warnings(path)
    }
}

fn load(path: &Path) -> Result<FittingProject, String> {
    load_with_warnings(path).map(|(project, _)| project)
}

fn contains_ci(haystack: &[u8], needle: &str) -> bool {
    let lower: Vec<u8> = haystack.iter().map(u8::to_ascii_lowercase).collect();
    lower
        .windows(needle.len())
        .any(|w| w == needle.to_ascii_lowercase().as_bytes())
}

/// No legacy identifier anywhere in what was written: the raw archive and every entry, or the
/// JSON document and its `.assets` folder.
fn assert_no_legacy_bytes(path: &Path) {
    let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();
    let raw = fs::read(path).unwrap();
    if fcraft::is_archive_path(path) {
        blobs.extend(entries(&raw));
    } else {
        let assets = PathBuf::from(format!("{}.assets", path.display()));
        if assets.is_dir() {
            for item in fs::read_dir(&assets).unwrap() {
                let item = item.unwrap().path();
                blobs.push((item.display().to_string(), fs::read(&item).unwrap()));
            }
        }
    }
    blobs.push((path.display().to_string(), raw));
    for (name, bytes) in blobs {
        for word in ["clothcraft", "marvelous"] {
            assert!(!contains_ci(&bytes, word), "{name} contains {word}");
        }
    }
}

fn comparable(mut p: FittingProject) -> serde_json::Value {
    p.state = None;
    p.mesh_signature = None;
    for path in p.file_paths_for_tests() {
        *path = PathBuf::new();
    }
    serde_json::to_value(&p).unwrap()
}

trait Paths {
    fn file_paths_for_tests(&mut self) -> Vec<&mut PathBuf>;
}
impl Paths for FittingProject {
    fn file_paths_for_tests(&mut self) -> Vec<&mut PathBuf> {
        let mut paths = vec![&mut self.avatar_path];
        if let Some(b) = self.board_background.as_mut() {
            paths.push(&mut b.path);
        }
        paths.extend(self.image_assets.iter_mut().map(|a| &mut a.path));
        paths.extend(self.scene_objects.iter_mut().map(|o| &mut o.path));
        if let Some(t) = self.animation_take.as_mut() {
            paths.push(&mut t.path);
        }
        paths
    }
}

#[test]
fn round_trip_gives_the_same_project_and_a_bit_identical_cache() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("garment.fcraft");
    p.save(&file).unwrap();
    let first = fs::read(&file).unwrap();
    assert_eq!(&first[30..38], b"mimetype");
    assert_eq!(&first[38..70], fcraft::MIMETYPE.as_bytes());

    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let (a, b) = (p.state.as_ref().unwrap(), loaded.state.as_ref().unwrap());
    assert_eq!(a.time.to_bits(), b.time.to_bits());
    let bits = |v: &[glam::DVec3]| -> Vec<u64> {
        v.iter()
            .flat_map(|p| p.to_array())
            .map(f64::to_bits)
            .collect()
    };
    assert_eq!(bits(&a.x), bits(&b.x));
    assert_eq!(bits(&a.v), bits(&b.v));
    assert_eq!(comparable(p.clone()), comparable(loaded.clone()));
    let scene = loaded.compile().unwrap();
    assert_eq!(bits(&scene.state.x), bits(&a.x));

    // Saving again, the same project or the reopened one, gives the same bytes.
    p.save(&file).unwrap();
    assert_eq!(fs::read(&file).unwrap(), first);
    let again = dir.path().join("again.fcraft");
    loaded.save(&again).unwrap();
    assert_eq!(fs::read(&again).unwrap(), first);

    // Converting to loose JSON and back keeps it too.
    let json = dir.path().join("loose.json");
    loaded.save(&json).unwrap();
    let back = load(&json).unwrap();
    assert_eq!(comparable(back), comparable(p));
}

#[test]
fn the_archive_has_the_documented_layout_and_no_private_data() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("layout.fcraft");
    p.save(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    let names: Vec<String> = entries(&bytes).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names[0], "mimetype");
    assert_eq!(names[1], "manifest.json");
    assert_eq!(names[2], "project.json");
    for expected in [
        "cache/state.json",
        "cache/x.f64",
        "cache/v.f64",
        "cache/triangles.u32",
        "preview.png",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} in {names:?}"
        );
    }
    assert!(names.iter().any(|n| n.starts_with("assets/avatar-")));

    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).unwrap();
        assert_eq!(
            entry.last_modified(),
            Some(zip::DateTime::default()),
            "{}",
            entry.name()
        );
        assert!(
            entry.extra_data().is_none_or(<[u8]>::is_empty),
            "{}",
            entry.name()
        );
        let stored = entry.compression() == zip::CompressionMethod::Stored;
        assert_eq!(
            stored,
            entry.name() == "mimetype" || entry.name().ends_with(".png")
        );
    }

    let manifest: serde_json::Value = serde_json::from_slice(&entries(&bytes)[1].1).unwrap();
    assert_eq!(manifest["format"], "fashioncraft-project");
    assert_eq!(manifest["min_reader_version"], 1);
    assert_eq!(manifest["units"]["length"], "m");
    assert!(
        manifest["axes"]["world_3d"]
            .as_str()
            .unwrap()
            .contains("+y up")
    );
    let project: serde_json::Value = serde_json::from_slice(&entries(&bytes)[2].1).unwrap();
    assert!(project["state"].is_null());
    assert_eq!(project["template"]["format"], TEMPLATE_FORMAT);
    assert!(
        project["avatar_path"]
            .as_str()
            .unwrap()
            .starts_with("assets/avatar-")
    );

    // Nothing about the machine or the person who saved it.
    let mut private: Vec<String> = vec![
        dir.path().display().to_string(),
        manifest_dir().display().to_string(),
        fashioncraft::document::temp_dir().display().to_string(),
    ];
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        private.push(home.to_string_lossy().into_owned());
    }
    for var in ["USER", "USERNAME", "LOGNAME", "HOSTNAME", "COMPUTERNAME"] {
        if let Some(value) = std::env::var_os(var).map(|v| v.to_string_lossy().into_owned())
            && value.len() >= 4
        {
            private.push(value);
        }
    }
    for (name, data) in entries(&bytes)
        .into_iter()
        .chain([("archive".into(), bytes.clone())])
    {
        for secret in &private {
            assert!(!contains_ci(&data, secret), "{name} contains {secret}");
        }
    }
}

#[test]
fn an_archive_without_cache_opens_without_a_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project_with_state(dir.path());
    p.state = None;
    let file = dir.path().join("plain.fcraft");
    p.save(&file).unwrap();
    let names: Vec<String> = entries(&fs::read(&file).unwrap())
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(!names.iter().any(|n| n.starts_with("cache/")), "{names:?}");
    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert!(loaded.state.is_none() && warnings.is_empty());
    loaded.compile().unwrap();
}

#[test]
fn damage_is_an_error_but_a_bad_cache_is_only_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("source.fcraft");
    p.save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    let flip = |name: &str| {
        let mut e = original.clone();
        let entry = e.iter_mut().find(|(n, _)| n.starts_with(name)).unwrap();
        let middle = entry.1.len() / 2;
        entry.1[middle] ^= 0x01;
        build(&e)
    };

    for broken in ["project.json", "assets/avatar-"] {
        let error = open_bytes(dir.path(), &flip(broken)).err().unwrap();
        assert!(
            error.contains("corrupt") && error.contains(broken),
            "{error}"
        );
    }

    let opened = open_bytes(dir.path(), &flip("cache/x.f64")).unwrap();
    assert!(opened.project.state.is_none());
    assert!(
        opened.warnings[0].contains("dropped"),
        "{:?}",
        opened.warnings
    );

    let mut mismatched = original.clone();
    edit_json(&mut mismatched, "cache/state.json", |v| {
        v["mesh_signature"] = "0000000000000000".into();
    });
    rehash(&mut mismatched);
    let opened = open_bytes(dir.path(), &build(&mismatched)).unwrap();
    assert!(opened.project.state.is_none());
    assert!(
        opened.warnings[0].contains("different pattern"),
        "{:?}",
        opened.warnings
    );
    opened.project.compile().unwrap();

    let bytes = fs::read(&file).unwrap();
    for cut in [bytes.len() / 2, bytes.len() - 5, 10] {
        let error = open_bytes(dir.path(), &bytes[..cut]).err().unwrap();
        assert!(error.contains("damaged or incomplete"), "{error}");
    }
    let error = open_bytes(dir.path(), b"{\"version\": 1}").err().unwrap();
    assert!(error.contains("damaged or incomplete"), "{error}");
}

#[test]
fn legacy_identifiers_are_refused_inside_an_archive() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("source.fcraft");
    p.save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    for tag in LEGACY_TEMPLATE_FORMATS {
        let mut e = original.clone();
        edit_json(&mut e, "project.json", |v| {
            v["template"]["format"] = (*tag).into()
        });
        rehash(&mut e);
        let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
        assert!(
            error.contains("legacy identifier")
                && !error.contains(tag)
                && error.contains("template.format"),
            "{error}"
        );
    }
    // Nested: the pieces an older build archived carry their clipboard's tag.
    let mut e = original.clone();
    edit_json(&mut e, "project.json", |v| {
        v["template"]["archive"] =
            serde_json::json!([{"pieces": {"format": "clothcraft-pattern-clipboard"}}]);
    });
    rehash(&mut e);
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(
        error.contains("template.archive[0].pieces.format"),
        "{error}"
    );
}

#[test]
fn unsafe_or_oversized_archives_are_refused_and_unknown_parts_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("source.fcraft");
    p.save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());

    for name in [
        "../evil.txt",
        "/absolute.txt",
        "assets\\windows.txt",
        "assets/../../up.txt",
        "C:/drive.txt",
    ] {
        let mut e = original.clone();
        e.push((name.into(), b"x".to_vec()));
        let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
        assert!(error.contains("unsafe entry"), "{name}: {error}");
    }

    // A symbolic link, even one the manifest does not list.
    let mut zip = zip::ZipWriter::new_append(Cursor::new(build(&original))).unwrap();
    zip.add_symlink(
        "assets/link",
        "/etc/passwd",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    let linked = zip.finish().unwrap().into_inner();
    let error = open_bytes(dir.path(), &linked).err().unwrap();
    assert!(error.contains("link or special file"), "{error}");

    // A repeated name (patched in place, since writers refuse it).
    let mut e = original.clone();
    e.push(("dupA".into(), b"one".to_vec()));
    e.push(("dupB".into(), b"two".to_vec()));
    let mut bytes = build(&e);
    for i in 0..bytes.len() - 4 {
        if &bytes[i..i + 4] == b"dupB" {
            bytes[i..i + 4].copy_from_slice(b"dupA");
        }
    }
    let error = open_bytes(dir.path(), &bytes).err().unwrap();
    assert!(error.contains("repeats"), "{error}");

    // Declared sizes past the limits.
    let mut e = original.clone();
    edit_json(&mut e, "manifest.json", |v| {
        v["entries"]["assets/huge.bin"] =
            serde_json::json!({"role": "asset", "bytes": 3u64 << 30, "sha256": "00"});
    });
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(error.contains("limits"), "{error}");

    let mut e = original.clone();
    for k in 0..=fcraft::MAX_ENTRIES {
        e.push((format!("extra/{k}"), Vec::new()));
    }
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(error.contains("limits"), "{error}");

    // A newer reader required.
    let mut e = original.clone();
    edit_json(&mut e, "manifest.json", |v| {
        v["min_reader_version"] = 2.into()
    });
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(error.contains("newer FashionCraft"), "{error}");

    // Not ours.
    let mut e = original.clone();
    e[0].1 = b"application/zip".to_vec();
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(
        error.contains("not a FashionCraft project archive"),
        "{error}"
    );
    let error = open_bytes(dir.path(), &build(&original[1..]))
        .err()
        .unwrap();
    assert!(
        error.contains("not a FashionCraft project archive"),
        "{error}"
    );

    // Unknown entries, keys and a newer format a version-1 reader may still read.
    let mut e = original.clone();
    e.push(("extras/notes.txt".into(), b"from a later version".to_vec()));
    edit_json(&mut e, "manifest.json", |v| {
        v["format_version"] = 2.into();
        v["later_key"] = serde_json::json!({"anything": [1, 2, 3]});
        v["entries"]["extras/thing.bin"] =
            serde_json::json!({"role": "later-role", "bytes": 0, "sha256": "x"});
    });
    let opened = open_bytes(dir.path(), &build(&e)).unwrap();
    assert!(opened.project.state.is_some());
    assert!(
        opened
            .warnings
            .iter()
            .any(|w| w.contains("newer FashionCraft"))
    );
}

#[test]
fn provenance_is_kept_derived_on_save_and_outside_the_drape_signature() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project_with_state(dir.path());
    let cotton = fashioncraft::fabrics::PRESETS
        .iter()
        .find(|f| f.id == "cotton")
        .unwrap();
    p.template.fabrics[0].properties = cotton.properties();
    p.state = None;
    p.state = Some(p.compile().unwrap().state);
    p.template.fabrics[0].provenance = Some(FabricProvenance::preset("cotton"));
    let file = dir.path().join("provenance.json");
    p.save(&file).unwrap();
    let loaded = load(&file).unwrap();
    assert_eq!(
        loaded.template.fabrics[0].provenance,
        Some(FabricProvenance::preset("cotton"))
    );
    // Recording where values came from never stales the saved drape.
    let mut relabelled = loaded.clone();
    relabelled.template.fabrics[0].provenance = Some(FabricProvenance::Custom);
    relabelled.compile().unwrap();

    let mut edited = loaded;
    edited.template.fabrics[0].properties.warp *= 1.5;
    edited.state = None;
    edited.save(&file).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        json["template"]["fabrics"][0]["provenance"],
        serde_json::json!({"kind": "preset", "preset": "cotton", "edited": true})
    );

    let measurements = fashioncraft::fabric_kit::Measurements::default();
    let fitted = edited.template.fabrics[0].properties.clone();
    edited.template.fabrics[0].provenance =
        Some(FabricProvenance::measured(&measurements, &fitted));
    edited.save(&file).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let saved = &json["template"]["fabrics"][0]["provenance"];
    assert_eq!(saved["kind"], "measured");
    assert_eq!(saved["edited"], false);
    assert_eq!(saved["measurement_sha256"].as_str().unwrap().len(), 64);
    edited.template.fabrics[0].properties.density += 0.01;
    edited.save(&file).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(json["template"]["fabrics"][0]["provenance"]["edited"], true);
}

#[test]
fn a_drape_signed_under_a_legacy_tag_still_verifies_in_loose_json() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("old.json");
    p.save(&file).unwrap();
    let garment = p.template.compile().unwrap();
    for tag in LEGACY_TEMPLATE_FORMATS {
        // What an earlier build wrote: its tag, and a signature taken over that tag.
        let mut old = p.template.clone();
        old.format = (*tag).into();
        let signature = fitting::mesh_signature(&old, &garment).unwrap();
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        value["template"]["format"] = (*tag).into();
        value["mesh_signature"] = signature.into();
        fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
        let (loaded, warnings) = load_with_warnings(&file).unwrap();
        assert_eq!(warnings, [fitting::LEGACY_DOCUMENT_WARNING]);
        assert_eq!(loaded.template.format, TEMPLATE_FORMAT);
        let scene = loaded.compile().unwrap();
        assert_eq!(scene.state.x, p.state.as_ref().unwrap().x);
        // In an archive the old signature no longer counts: the drape is dropped, not fatal.
        let archive = dir.path().join("converted.fcraft");
        loaded.save(&archive).unwrap();
        assert!(load(&archive).unwrap().state.is_some());
        let mut e = entries(&fs::read(&archive).unwrap());
        edit_json(&mut e, "cache/state.json", |v| {
            v["mesh_signature"] = signature_of(&loaded, tag).into()
        });
        rehash(&mut e);
        let opened = open_bytes(dir.path(), &build(&e)).unwrap();
        assert!(opened.project.state.is_none());
        p.save(&file).unwrap();
    }
}

fn signature_of(p: &FittingProject, tag: &str) -> String {
    let garment = p.template.compile().unwrap();
    let mut old = p.template.clone();
    old.format = tag.into();
    fitting::mesh_signature(&old, &garment).unwrap()
}

#[test]
fn historical_templates_open_and_save_with_fashioncraft_names_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut files: Vec<PathBuf> = fs::read_dir(manifest_dir().join("examples/templates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.extend(
        fs::read_dir(manifest_dir().join("tests/fixtures/rewrite"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.ends_with(".json") && !name.starts_with("invalid-") && name != "manifest.json"
            }),
    );
    files.sort();
    assert!(files.len() >= 12, "{files:?}");
    for source in files {
        let text = fs::read_to_string(&source).unwrap();
        assert!(
            text.contains("\"clothcraft-template\""),
            "{}",
            source.display()
        );
        for tag in LEGACY_TEMPLATE_FORMATS {
            let text = text.replace("\"clothcraft-template\"", &format!("\"{tag}\""));
            let template: GarmentTemplate =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", source.display()));
            template.compile().unwrap();
            let mut p = FittingProject::basic(
                fashioncraft::garment::presets::GarmentKind::Tshirt,
                0,
                avatar_in(dir.path()),
            );
            p.template = template;
            let stem = source.file_stem().unwrap().to_string_lossy();
            for extension in ["json", "fcraft"] {
                let out = dir.path().join(format!("{stem}.{extension}"));
                p.save(&out).unwrap();
                assert_no_legacy_bytes(&out);
                load(&out).unwrap().compile().unwrap();
            }
        }
    }
}

/// Projects written by earlier builds: `tests/fixtures/legacy-projects` (see its README).
#[test]
fn projects_saved_by_earlier_builds_open_keep_their_drape_and_convert_on_save() {
    let root = manifest_dir().join("tests/fixtures/legacy-projects");
    let dir = tempfile::tempdir().unwrap();
    for (folder, tag) in [
        ("fashioncraft-0.2.8", "clothcraft-template"),
        ("clothcraft-upstream", "marvelous-cloth-template"),
    ] {
        let source = root.join(folder).join("fitting-project.json");
        let text = fs::read_to_string(&source).unwrap();
        assert!(text.contains(&format!("\"{tag}\"")), "{folder}");
        let (loaded, warnings) = load_with_warnings(&source).unwrap();
        assert_eq!(warnings, [fitting::LEGACY_DOCUMENT_WARNING], "{folder}");
        assert!(
            loaded.state.is_some(),
            "{folder}: the fixture keeps its saved drape"
        );
        // The drape was signed under the old tag and still verifies.
        let scene = loaded.compile().unwrap_or_else(|e| panic!("{folder}: {e}"));
        let saved_x = &loaded.state.as_ref().unwrap().x;
        assert_eq!(&scene.state.x, saved_x, "{folder}");
        for extension in ["json", "fcraft"] {
            // Loose JSON names its assets folder after the file: keep the folder's name out.
            let out = dir
                .path()
                .join(format!("converted-{}.{extension}", tag.len()));
            loaded.save(&out).unwrap();
            assert_no_legacy_bytes(&out);
            let (again, warnings) = load_with_warnings(&out).unwrap();
            assert!(warnings.is_empty(), "{folder}.{extension}: {warnings:?}");
            assert_eq!(
                &again.compile().unwrap().state.x,
                saved_x,
                "{folder}.{extension}"
            );
        }
    }
}

#[test]
fn pose_files_and_clipboard_text_of_earlier_builds_still_read() {
    use fashioncraft::avatar_rig::Pose;
    let pose = Pose::default().to_file().unwrap();
    assert!(pose.contains("\"fashioncraft-pose\"") && !pose.contains("clothcraft"));
    let legacy = pose.replace("fashioncraft-pose", "clothcraft-pose");
    assert_eq!(Pose::from_file(&legacy).unwrap(), Pose::default());
    assert!(Pose::from_file(&pose.replace("fashioncraft-pose", "other-pose")).is_err());

    use fashioncraft::authoring::clipboard::PatternClipboard;
    let template = GarmentTemplate::two_panel_demo();
    let text = PatternClipboard::capture(&template, &[template.panels[0].id.clone()])
        .unwrap()
        .to_text()
        .unwrap();
    assert!(text.contains("\"fashioncraft-pattern-clipboard\""));
    assert!(text.contains("\"fashioncraft-template\""));
    let legacy = text
        .replace(
            "fashioncraft-pattern-clipboard",
            "clothcraft-pattern-clipboard",
        )
        .replace("fashioncraft-template", "clothcraft-template");
    let read = PatternClipboard::from_text(&legacy).unwrap();
    let again = read.to_text().unwrap();
    assert!(!again.contains("clothcraft"), "{again}");
}

#[test]
fn reports_and_metrics_carry_fashioncraft_names() {
    let template = GarmentTemplate::two_panel_demo();
    let metrics = fashioncraft::garment::production_metrics::report(&template).unwrap();
    let json = serde_json::to_string(&metrics).unwrap();
    assert!(json.contains("fashioncraft-net-material-metrics") && !json.contains("clothcraft"));
}

#[test]
fn stricter_archive_rules_hold() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("source.fcraft");
    p.save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());

    // A project.json carrying the drape itself is not a FashionCraft archive's layout.
    let state = serde_json::to_value(p.state.as_ref().unwrap()).unwrap();
    let mut e = original.clone();
    edit_json(&mut e, "project.json", |v| v["state"] = state);
    rehash(&mut e);
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(error.contains("belongs in cache/"), "{error}");

    // Names differing only by case, and names Windows cannot create.
    for extra in [
        vec![("assets/Photo.png", "a"), ("assets/photo.png", "b")],
        vec![("assets/con.txt", "a")],
        vec![("assets/aux", "a")],
    ] {
        let mut e = original.clone();
        e.extend(
            extra
                .iter()
                .map(|(n, d)| (n.to_string(), d.as_bytes().to_vec())),
        );
        assert!(open_bytes(dir.path(), &build(&e)).is_err(), "{extra:?}");
    }

    // End-of-central-directory counts that disagree: readers could list different entries.
    let mut bytes = fs::read(&file).unwrap();
    let eocd = bytes.len() - 22;
    assert_eq!(&bytes[eocd..eocd + 4], &[0x50, 0x4b, 0x05, 0x06]);
    bytes[eocd + 8] = bytes[eocd + 8].wrapping_add(1);
    let error = open_bytes(dir.path(), &bytes).err().unwrap();
    assert!(error.contains("damaged or incomplete"), "{error}");

    // Two opens never share a folder.
    let a = load(&file).unwrap();
    let b = load(&file).unwrap();
    assert_ne!(a.avatar_path.parent(), b.avatar_path.parent());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = a.avatar_path.parent().unwrap().parent().unwrap();
        let mode = fs::metadata(folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{}: {mode:o}", folder.display());
    }
}

#[test]
fn a_missing_avatar_warns_or_falls_back_to_the_bundled_one() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    let avatar = original
        .iter()
        .find(|(n, _)| n.starts_with("assets/avatar-"))
        .unwrap()
        .0
        .clone();
    let without = |bundled: Option<serde_json::Value>| {
        let mut e: Vec<_> = original
            .iter()
            .filter(|(n, _)| *n != avatar)
            .cloned()
            .collect();
        edit_json(&mut e, "manifest.json", |v| {
            v["entries"].as_object_mut().unwrap().remove(&avatar);
            v["avatar"] = serde_json::json!({"entry": avatar, "bundled": bundled});
        });
        build(&e)
    };
    let opened = open_bytes(dir.path(), &without(None)).unwrap();
    assert!(
        opened
            .warnings
            .iter()
            .any(|w| w.contains("choose an avatar")),
        "{:?}",
        opened.warnings
    );

    let mannequin = manifest_dir().join("assets/makehuman/mannequin.obj");
    let sha = sha256_hex(&fs::read(&mannequin).unwrap());
    let opened = open_bytes(
        dir.path(),
        &without(Some(
            serde_json::json!({"id": "makehuman/mannequin.obj", "sha256": sha}),
        )),
    )
    .unwrap();
    assert!(
        opened
            .project
            .avatar_path
            .ends_with("makehuman/mannequin.obj")
    );
    // A hint whose hash does not match the shipped file is not followed.
    let opened = open_bytes(
        dir.path(),
        &without(Some(
            serde_json::json!({"id": "makehuman/mannequin.obj", "sha256": "00"}),
        )),
    )
    .unwrap();
    assert!(
        opened
            .warnings
            .iter()
            .any(|w| w.contains("choose an avatar"))
    );
}

#[test]
fn provenance_is_recorded_only_from_what_happened() {
    use fashioncraft::authoring::{Command, apply};
    let template = GarmentTemplate::two_panel_demo();
    let panel = template.panels[0].id.clone();
    let fabric = template.fabrics[0].clone();
    assert!(fabric.provenance.is_none());
    let edit = |template: &GarmentTemplate, name: &str, properties, provenance| {
        apply(
            template,
            Command::Fabric {
                panel: panel.clone(),
                name: name.into(),
                properties,
                all_panels: true,
                provenance,
            },
        )
        .unwrap()
        .template
    };
    // A rename of a fabric of unknown source records nothing.
    let renamed = edit(&template, "Renamed", fabric.properties.clone(), None);
    assert_eq!(renamed.fabrics[0].provenance, None);
    // Typed-in values do.
    let mut typed = fabric.properties.clone();
    typed.density *= 1.1;
    let custom = edit(&renamed, "Renamed", typed.clone(), None);
    assert_eq!(custom.fabrics[0].provenance, Some(FabricProvenance::Custom));
    // A chosen preset is recorded, and later typing keeps it (edited is derived on save).
    let cotton = fashioncraft::fabrics::PRESETS
        .iter()
        .find(|f| f.id == "cotton")
        .unwrap();
    let chosen = edit(
        &custom,
        "Cotton",
        cotton.properties(),
        Some(FabricProvenance::preset("cotton")),
    );
    assert_eq!(
        chosen.fabrics[0].provenance,
        Some(FabricProvenance::preset("cotton"))
    );
    let retyped = edit(&chosen, "Cotton", typed, None);
    assert_eq!(
        retyped.fabrics[0].provenance,
        Some(FabricProvenance::preset("cotton"))
    );
}

#[test]
fn the_writer_applies_the_readers_limits() {
    let small = vec![("project.json".to_string(), b"{}".to_vec(), "project")];
    fcraft::within_reader_limits(b"{}", &small).unwrap();
    let too_many: Vec<(String, Vec<u8>, &str)> = (0..fcraft::MAX_ENTRIES)
        .map(|k| (format!("assets/extra-{k}.bin"), vec![1], "asset"))
        .collect();
    let error = fcraft::within_reader_limits(b"{}", &too_many)
        .err()
        .unwrap();
    assert!(error.contains("too large for a .fcraft file"), "{error}");
    let big_project = vec![(
        "project.json".to_string(),
        vec![b' '; (64 << 20) + 1],
        "project",
    )];
    assert!(fcraft::within_reader_limits(b"{}", &big_project).is_err());
}

/// Measurements that differ from the defaults, so a lost field would show.
fn workshop_measurements() -> fashioncraft::fabric_kit::Measurements {
    use fashioncraft::fabric_kit::{Measurements, Reading};
    Measurements {
        gsm: 182.5,
        thickness_mm: 0.42,
        warp: vec![
            Reading {
                load_g: 100.,
                length_mm: 100.8,
            },
            Reading {
                load_g: 300.,
                length_mm: 102.1,
            },
        ],
        overhang_warp_mm: Some(41.),
        slide_angle_degrees: Some(23.5),
        ..Measurements::default()
    }
}

#[test]
fn a_measured_fabric_keeps_its_measurements_in_json_and_in_an_archive() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project_with_state(dir.path());
    let measurements = workshop_measurements();
    let fitted = p.template.fabrics[0].properties.clone();
    let provenance = FabricProvenance::measured(&measurements, &fitted);
    p.template.fabrics[0].provenance = Some(provenance.clone());

    // Loose JSON: the measurements are written out, and read back unchanged and without warning.
    let file = dir.path().join("measured.json");
    p.save(&file).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let saved = &json["template"]["fabrics"][0]["provenance"];
    assert_eq!(saved["kind"], "measured");
    assert_eq!(
        saved["measurements"],
        serde_json::to_value(&measurements).unwrap()
    );
    assert_eq!(saved["measurements"]["gsm"], 182.5);
    assert_eq!(saved["measurements"]["warp"][1]["length_mm"], 102.1);
    assert_eq!(
        saved["measurement_sha256"],
        fashioncraft::garment::template::canonical_sha256(&measurements)
    );
    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        loaded.template.fabrics[0].provenance,
        Some(provenance.clone())
    );
    assert!(loaded.state.is_some());

    // `.fcraft`: the same inside project.json.
    let archive = dir.path().join("measured.fcraft");
    p.save(&archive).unwrap();
    let e = entries(&fs::read(&archive).unwrap());
    let project_json = &e.iter().find(|(n, _)| n == "project.json").unwrap().1;
    let value: serde_json::Value = serde_json::from_slice(project_json).unwrap();
    assert_eq!(
        value["template"]["fabrics"][0]["provenance"]["measurements"],
        serde_json::to_value(&measurements).unwrap()
    );
    let (opened, warnings) = load_with_warnings(&archive).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(opened.template.fabrics[0].provenance, Some(provenance));
    assert!(opened.state.is_some());
}

#[test]
fn hash_only_provenance_still_loads_and_a_mismatch_only_warns() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = project_with_state(dir.path());
    let measurements = workshop_measurements();
    let fitted = p.template.fabrics[0].properties.clone();
    p.template.fabrics[0].provenance = Some(FabricProvenance::measured(&measurements, &fitted));
    let name = p.template.fabrics[0].name.clone();
    let file = dir.path().join("measured.json");
    p.save(&file).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let rewrite = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut value = original.clone();
        edit(&mut value["template"]["fabrics"][0]["provenance"]);
        fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
    };

    // What earlier builds of this change wrote: hashes only. It opens, and saving invents nothing.
    rewrite(&|v| {
        v.as_object_mut().unwrap().remove("measurements");
    });
    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let Some(FabricProvenance::Measured {
        measurements: None,
        measurement_sha256,
        ..
    }) = &loaded.template.fabrics[0].provenance
    else {
        panic!("{:?}", loaded.template.fabrics[0].provenance)
    };
    assert_eq!(
        *measurement_sha256,
        fashioncraft::garment::template::canonical_sha256(&measurements)
    );
    assert!(loaded.state.is_some());
    loaded.save(&file).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(
        json["template"]["fabrics"][0]["provenance"]
            .get("measurements")
            .is_none()
    );

    // Measurements that no longer match their hash: the file opens, the fabric keeps its
    // values and its drape, and opening warns once.
    rewrite(&|v| v["measurements"]["gsm"] = serde_json::json!(999.0));
    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert_eq!(warnings, [fitting::measurements_warning(&name)]);
    assert_eq!(loaded.template.fabrics[0].properties, fitted);
    assert!(
        loaded.template.fabrics[0]
            .provenance
            .as_ref()
            .unwrap()
            .measurements_disagree()
    );
    assert!(loaded.state.is_some());

    // The same inside an archive.
    let archive = dir.path().join("measured.fcraft");
    p.save(&archive).unwrap();
    let mut e = entries(&fs::read(&archive).unwrap());
    edit_json(&mut e, "project.json", |v| {
        v["template"]["fabrics"][0]["provenance"]["measurements"]["gsm"] = serde_json::json!(999.0)
    });
    rehash(&mut e);
    let opened = open_bytes(dir.path(), &build(&e)).unwrap();
    assert_eq!(opened.warnings, [fitting::measurements_warning(&name)]);
    assert_eq!(opened.project.template.fabrics[0].properties, fitted);
    assert!(opened.project.state.is_some());
}

/// The `fashioncraft-open-*` folders below `root`.
fn extraction_folders(root: &Path) -> Vec<PathBuf> {
    let Ok(items) = fs::read_dir(root) else {
        return Vec::new();
    };
    items
        .flatten()
        .map(|i| i.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(fcraft::EXTRACTION_PREFIX))
        })
        .collect()
}

/// Writes `value` over a field of `name`'s local header (offset `local` from its signature)
/// and of its central-directory record (offset `central`), wherever one is given.
fn patch_header(
    bytes: &mut [u8],
    name: &str,
    local: Option<usize>,
    central: Option<usize>,
    value: &[u8],
) {
    let n = name.as_bytes();
    let u16_at = |b: &[u8], i: usize| usize::from(u16::from_le_bytes([b[i], b[i + 1]]));
    let mut patched = 0;
    for i in 0..bytes.len().saturating_sub(46 + n.len()) {
        let at = |sig: [u8; 4], name_len: usize, name_at: usize| {
            bytes[i..i + 4] == sig
                && u16_at(bytes, i + name_len) == n.len()
                && &bytes[i + name_at..i + name_at + n.len()] == n
        };
        let target = if local.is_some() && at([0x50, 0x4b, 0x03, 0x04], 26, 30) {
            local
        } else if central.is_some() && at([0x50, 0x4b, 0x01, 0x02], 28, 46) {
            central
        } else {
            None
        };
        if let Some(offset) = target {
            bytes[i + offset..i + offset + value.len()].copy_from_slice(value);
            patched += 1;
        }
    }
    assert!(patched > 0, "no header of {name}");
}

fn avatar_entry(e: &[(String, Vec<u8>)]) -> String {
    e.iter()
        .map(|(n, _)| n.clone())
        .find(|n| n.starts_with("assets/avatar-") && n.ends_with(".obj"))
        .unwrap()
}

#[test]
fn a_failed_open_leaves_no_folder_and_a_successful_one_leaves_one() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    let root = dir.path().join("root");

    // Refused after its assets were already extracted: a path the archive does not hold.
    let mut e = original.clone();
    edit_json(&mut e, "project.json", |v| {
        v["board_background"] = serde_json::json!({
            "path": "assets/missing.png", "origin_m": [0.0, 0.0], "width_m": 1.0, "opacity": 0.5
        })
    });
    rehash(&mut e);
    let broken = dir.path().join("broken.fcraft");
    fs::write(&broken, build(&e)).unwrap();
    let error = fcraft::open_in(&broken, &root).err().unwrap();
    assert!(error.contains("not in the archive"), "{error}");
    // Refused half-way through extracting: a damaged asset.
    let mut e = original.clone();
    let avatar = avatar_entry(&e);
    e.iter_mut().find(|(n, _)| *n == avatar).unwrap().1[3] ^= 1;
    fs::write(&broken, build(&e)).unwrap();
    assert!(fcraft::open_in(&broken, &root).is_err());
    assert_eq!(extraction_folders(&root), Vec::<PathBuf>::new());

    let opened = fcraft::open_in(&file, &root).unwrap();
    assert_eq!(
        extraction_folders(&root),
        std::slice::from_ref(&opened.folder)
    );
    assert!(opened.project.avatar_path.starts_with(&opened.folder));
}

/// Removes an open's extracted files, and the folder itself where the system allows it while
/// its lock file is open (Windows does not).
fn remove_extracted(opened: &fcraft::Opened) {
    if fs::remove_dir_all(&opened.folder).is_err() {
        fs::remove_dir_all(opened.folder.join("assets")).unwrap();
    }
    assert!(!opened.project.avatar_path.exists());
}

/// The `assets/` entries of an archive, by name.
fn asset_entries(path: &Path) -> Vec<(String, Vec<u8>)> {
    entries(&fs::read(path).unwrap())
        .into_iter()
        .filter(|(n, _)| n.starts_with("assets/"))
        .collect()
}

#[test]
fn saving_needs_neither_the_extracted_files_nor_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let original = asset_entries(&file);
    assert!(original.iter().any(|(n, _)| n.ends_with(".obj")));
    let root = dir.path().join("root");
    let opened = fcraft::open_in(&file, &root).unwrap();
    let kept = opened.project.opened_assets.as_ref().unwrap();
    assert_eq!(
        kept.bytes(),
        original.iter().map(|(_, d)| d.len() as u64).sum::<u64>()
    );
    // A cleaning tool takes the extracted files, and the archive is deleted or moved away.
    remove_extracted(&opened);
    fs::remove_file(&file).unwrap();

    let archive = dir.path().join("again.fcraft");
    opened.project.save(&archive).unwrap();
    assert_eq!(asset_entries(&archive), original);
    remove_extracted(&opened);
    let json = dir.path().join("again.json");
    opened.project.save(&json).unwrap();
    let back = load(&json).unwrap();
    let avatar = original.iter().find(|(n, _)| n.ends_with(".obj")).unwrap();
    assert_eq!(fs::read(&back.avatar_path).unwrap(), avatar.1);
    assert!(back.state.is_some());

    // An extracted file overwritten with other bytes is put back too.
    fs::write(&opened.project.avatar_path, b"v 0 0 0\n").unwrap();
    let third = dir.path().join("third.fcraft");
    opened.project.save(&third).unwrap();
    assert_eq!(asset_entries(&third), original);
}

#[test]
fn an_avatar_chosen_after_opening_is_saved_instead_of_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let root = dir.path().join("root");
    let mut opened = fcraft::open_in(&file, &root).unwrap();
    remove_extracted(&opened);
    let other = dir.path().join("other.obj");
    let replaced = BOX_OBJ.replace("v -0.15", "v -0.17");
    fs::write(&other, &replaced).unwrap();
    opened.project.avatar_path = other.clone();
    opened.project.state = None;
    fs::remove_file(&file).unwrap();
    for saved in [
        dir.path().join("relinked.fcraft"),
        dir.path().join("relinked.json"),
    ] {
        opened.project.save(&saved).unwrap();
        let back = load(&saved).unwrap();
        assert_eq!(fs::read_to_string(&back.avatar_path).unwrap(), replaced);
    }
}

/// Drafting another garment on an opened project's avatar keeps what the open extracted: the
/// avatar still lives there.
#[test]
fn a_garment_drafted_on_an_opened_avatar_still_saves_without_the_extracted_files() {
    use fashioncraft::agent_headless::{HeadlessOptions, HeadlessSession};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    FittingProject::basic(
        fashioncraft::garment::presets::GarmentKind::Tshirt,
        0,
        manifest_dir().join("assets/makehuman/mannequin.obj"),
    )
    .save(&file)
    .unwrap();
    let original = asset_entries(&file);
    assert!(original.iter().any(|(n, _)| n.ends_with(".obj")));
    for (tool, arguments) in [
        (
            "draft_garment",
            serde_json::json!({"kind": "skirt", "mode": "replace"}),
        ),
        (
            "garment_spec",
            serde_json::json!({"kind": "dress", "mode": "replace"}),
        ),
    ] {
        let root = dir.path().join(format!("root-{tool}"));
        let source = dir.path().join(format!("{tool}-source.fcraft"));
        fs::copy(&file, &source).unwrap();
        let opened = fcraft::open_in(&source, &root).unwrap();
        let before = opened.project.template.name.clone();
        let (folder, avatar) = (opened.folder.clone(), opened.project.avatar_path.clone());
        let options = HeadlessOptions {
            documents_dir: dir.path().join("documents"),
            work_dir: dir.path().join("work"),
            sim_seconds_cap: 0.,
            ..Default::default()
        };
        let mut session = HeadlessSession::new(opened.project, options).unwrap();
        let result = session.call_tool(tool, &arguments);
        assert_ne!(
            session.project.template.name,
            before,
            "{tool}: {}",
            result.joined_text()
        );
        assert_eq!(session.project.avatar_path, avatar, "{tool}");

        // The folder still counts as in use.
        let stale = fcraft::remove_stale_extractions(&root, std::time::Duration::ZERO);
        assert_eq!(stale, 0, "{tool}");
        // And the save needs neither it nor the archive.
        if fs::remove_dir_all(&folder).is_err() {
            fs::remove_dir_all(folder.join("assets")).unwrap();
        }
        fs::remove_file(&source).unwrap();
        assert!(!avatar.exists());
        let saved = dir.path().join(format!("{tool}.fcraft"));
        session.project.save(&saved).unwrap();
        assert_eq!(asset_entries(&saved), original, "{tool}");
    }
}

#[test]
fn a_recovery_snapshot_outlives_the_extraction_folder() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    let p = project_with_state(dir.path());
    p.save(&file).unwrap();
    let avatar = asset_entries(&file)
        .into_iter()
        .find(|(n, _)| n.ends_with(".obj"))
        .unwrap()
        .1;
    let root = dir.path().join("root");
    let sessions = dir.path().join("session");
    fs::create_dir_all(&sessions).unwrap();
    for cleanup_first in [true, false] {
        // The desktop writes its recovery snapshot as an ordinary save of the open project.
        let opened = fcraft::open_in(&file, &root).unwrap();
        let recovery = sessions.join(format!("recovery-{cleanup_first}.json"));
        opened.project.save(&recovery).unwrap();
        let text = fs::read_to_string(&recovery).unwrap();
        assert!(
            !text.contains(root.to_str().unwrap()) && !text.contains(fcraft::EXTRACTION_PREFIX)
        );
        // Then the process ends without saving: the lock goes with it.
        drop(opened);
        assert_eq!(extraction_folders(&root).len(), 1);
        // Three days pass; the next start cleans before or after the snapshot is restored.
        let three_days = std::time::Duration::ZERO;
        if cleanup_first {
            assert_eq!(fcraft::remove_stale_extractions(&root, three_days), 1);
        }
        let restored = load(&recovery).unwrap();
        if !cleanup_first {
            assert_eq!(fcraft::remove_stale_extractions(&root, three_days), 1);
        }
        assert!(extraction_folders(&root).is_empty());
        assert_eq!(fs::read(&restored.avatar_path).unwrap(), avatar);
        assert_eq!(
            restored.state.as_ref().unwrap().x,
            p.state.as_ref().unwrap().x
        );
        let kept = sessions.join(format!("kept-{cleanup_first}.fcraft"));
        restored.save(&kept).unwrap();
        assert!(load(&kept).unwrap().state.is_some());
    }
}

#[test]
fn stale_extraction_folders_are_removed_unless_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    // Open in this process: its lock is held for as long as the project lives.
    let opened = fcraft::open_in(&file, &root).unwrap();
    let ours = opened.folder.clone();
    let left = root.join(format!("{}left", fcraft::EXTRACTION_PREFIX));
    fs::create_dir_all(left.join("assets")).unwrap();
    fs::write(left.join(".in-use"), b"").unwrap();
    let busy = root.join(format!("{}busy", fcraft::EXTRACTION_PREFIX));
    fs::create_dir_all(&busy).unwrap();
    let held = fs::File::create(busy.join(".in-use")).unwrap();
    held.try_lock().unwrap();
    let other = root.join("someone-else");
    fs::create_dir_all(&other).unwrap();

    let removed = fcraft::remove_stale_extractions(&root, std::time::Duration::ZERO);
    assert_eq!(removed, 1);
    assert!(!left.exists());
    assert!(busy.exists() && ours.exists() && other.exists());
    // Recent folders stay whatever their state.
    drop(held);
    assert_eq!(
        fcraft::remove_stale_extractions(&root, fcraft::STALE_EXTRACTION),
        0
    );
    // Once the project is gone, its folder is no longer in use.
    drop(opened);
    assert_eq!(
        fcraft::remove_stale_extractions(&root, std::time::Duration::ZERO),
        2
    );
    assert!(!ours.exists() && !busy.exists() && other.exists());
}

#[test]
fn unreadable_provenance_and_manifest_extras_do_not_stop_an_open() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let name = p.template.fabrics[0].name.clone();
    let file = dir.path().join("source.json");
    p.save(&file).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();

    // A kind a later version may add: the file opens, says so, and the fabric's source is
    // unknown from then on.
    let mut value = original.clone();
    value["template"]["fabrics"][0]["provenance"] =
        serde_json::json!({"kind": "lab_tested", "lab": "somewhere", "report": 7});
    fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert_eq!(warnings, [fitting::unrecognized_provenance_warning(&name)]);
    assert_eq!(loaded.template.fabrics[0].provenance, None);
    assert!(loaded.state.is_some());
    let out = dir.path().join("out.json");
    loaded.save(&out).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    assert!(json["template"]["fabrics"][0].get("provenance").is_none());

    // A field a later version may add to a known kind is ignored.
    let mut value = original.clone();
    value["template"]["fabrics"][0]["provenance"] =
        serde_json::json!({"kind": "preset", "preset": "cotton", "edited": false, "lot": "A7"});
    fs::write(&file, serde_json::to_vec(&value).unwrap()).unwrap();
    let (loaded, warnings) = load_with_warnings(&file).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        loaded.template.fabrics[0].provenance,
        Some(FabricProvenance::preset("cotton"))
    );

    // The same inside an archive.
    let archive = dir.path().join("source.fcraft");
    p.save(&archive).unwrap();
    let mut e = entries(&fs::read(&archive).unwrap());
    edit_json(&mut e, "project.json", |v| {
        v["template"]["fabrics"][0]["provenance"] = serde_json::json!({"kind": "lab_tested"})
    });
    // Descriptive manifest parts are optional; a listed entry still needs its hash.
    edit_json(&mut e, "manifest.json", |v| {
        let m = v.as_object_mut().unwrap();
        m.remove("writer");
        m.remove("axes");
        m["units"] = serde_json::json!({"length": "m"});
    });
    rehash(&mut e);
    let opened = open_bytes(dir.path(), &build(&e)).unwrap();
    assert_eq!(
        opened.warnings,
        [fitting::unrecognized_provenance_warning(&name)]
    );
    assert!(opened.project.state.is_some());
    edit_json(&mut e, "manifest.json", |v| {
        v["entries"]["project.json"]
            .as_object_mut()
            .unwrap()
            .remove("sha256");
    });
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(error.contains("manifest.json is not valid"), "{error}");
}

#[test]
fn unsafe_paths_in_the_manifest_or_the_project_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    for bad in ["/etc/passwd", "assets/../x", "../x"] {
        // As a manifest key.
        let mut e = original.clone();
        edit_json(&mut e, "manifest.json", |v| {
            v["entries"][bad] = serde_json::json!({"role": "asset", "bytes": 1, "sha256": "00"})
        });
        let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
        assert!(error.contains("unsafe entry"), "{bad}: {error}");
        // As the avatar's path and as another file's path in project.json.
        for field in ["avatar_path", "board_background"] {
            let mut e = original.clone();
            edit_json(&mut e, "project.json", |v| {
                v[field] = if field == "avatar_path" {
                    bad.into()
                } else {
                    serde_json::json!({
                        "path": bad, "origin_m": [0.0, 0.0], "width_m": 1.0, "opacity": 0.5
                    })
                }
            });
            rehash(&mut e);
            let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
            assert!(error.contains("unsafe entry"), "{bad} in {field}: {error}");
        }
    }
    // A path inside assets/ the archive does not hold.
    let mut e = original.clone();
    edit_json(&mut e, "project.json", |v| {
        v["board_background"] = serde_json::json!({
            "path": "assets/not-here.png", "origin_m": [0.0, 0.0], "width_m": 1.0, "opacity": 0.5
        })
    });
    rehash(&mut e);
    let error = open_bytes(dir.path(), &build(&e)).err().unwrap();
    assert!(error.contains("not in the archive"), "{error}");
}

#[test]
fn entry_headers_that_lie_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    let avatar = avatar_entry(&original);
    let good = build(&original);

    // A deflate stream that expands past the size its headers declare.
    let declared = 50u32;
    let mut e = original.clone();
    let data = e.iter().find(|(n, _)| *n == avatar).unwrap().1.clone();
    assert!(data.len() > declared as usize * 2);
    edit_json(&mut e, "manifest.json", |v| {
        v["entries"][&avatar] = serde_json::json!({
            "role": "asset",
            "bytes": declared,
            "sha256": sha256_hex(&data[..declared as usize]),
        })
    });
    let mut bytes = build(&e);
    patch_header(
        &mut bytes,
        &avatar,
        Some(22),
        Some(24),
        &declared.to_le_bytes(),
    );
    let error = open_bytes(dir.path(), &bytes).err().unwrap();
    assert!(
        error.contains(&avatar) && error.contains("corrupt"),
        "{error}"
    );

    // A central-directory size past the entry limit, refused before anything is read.
    let mut bytes = good.clone();
    let huge = u32::try_from(fcraft::MAX_ENTRY_BYTES + 1).unwrap();
    patch_header(&mut bytes, &avatar, None, Some(24), &huge.to_le_bytes());
    let error = open_bytes(dir.path(), &bytes).err().unwrap();
    assert!(error.contains("limits"), "{error}");

    // Encrypted, and a compression FashionCraft does not read.
    let mut bytes = good.clone();
    patch_header(&mut bytes, &avatar, Some(6), Some(8), &1u16.to_le_bytes());
    let error = open_bytes(dir.path(), &bytes).err().unwrap();
    assert!(error.contains("encrypted"), "{error}");
    let mut bytes = good.clone();
    patch_header(&mut bytes, &avatar, Some(8), Some(10), &12u16.to_le_bytes());
    let error = open_bytes(dir.path(), &bytes).err().unwrap();
    assert!(error.contains("unsupported compression"), "{error}");
}

#[test]
fn the_mimetype_must_be_first_stored_and_exact() {
    use zip::{CompressionMethod, write::SimpleFileOptions};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("source.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    let not_ours = |bytes: &[u8]| {
        let error = open_bytes(dir.path(), bytes).err().unwrap();
        assert!(
            error.contains("not a FashionCraft project archive")
                || error.contains("damaged or incomplete"),
            "{error}"
        );
    };
    // Deflated.
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in &original {
        zip.start_file(
            name.as_str(),
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    not_ours(&zip.finish().unwrap().into_inner());
    // The right type with something after it.
    let mut e = original.clone();
    e[0].1 = format!("{}x", fcraft::MIMETYPE).into_bytes();
    not_ours(&build(&e));
    // Not at the start of the file.
    let mut bytes = b"PK-junk-".to_vec();
    bytes.extend(build(&original));
    not_ours(&bytes);
}

#[test]
fn the_cache_is_raw_little_endian_and_a_bad_one_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let p = project_with_state(dir.path());
    let file = dir.path().join("source.fcraft");
    p.save(&file).unwrap();
    let original = entries(&fs::read(&file).unwrap());
    let get = |name: &str| original.iter().find(|(n, _)| n == name).unwrap().1.clone();
    let state = p.state.as_ref().unwrap();
    let little_endian: Vec<u8> = state
        .x
        .iter()
        .flat_map(|p| [p.x, p.y, p.z])
        .flat_map(f64::to_le_bytes)
        .collect();
    assert_eq!(get("cache/x.f64"), little_endian);
    let v: Vec<u8> = state
        .v
        .iter()
        .flat_map(|p| [p.x, p.y, p.z])
        .flat_map(f64::to_le_bytes)
        .collect();
    assert_eq!(get("cache/v.f64"), v);

    let dropped = |e: Vec<(String, Vec<u8>)>, why: &str| {
        let opened = open_bytes(dir.path(), &build(&e)).unwrap();
        assert!(opened.project.state.is_none(), "{why}");
        assert!(
            opened.warnings.iter().any(|w| w.contains("dropped")),
            "{why}: {:?}",
            opened.warnings
        );
        opened.project.compile().unwrap();
    };
    // One vertex short.
    let mut e = original.clone();
    e.iter_mut()
        .find(|(n, _)| n == "cache/x.f64")
        .unwrap()
        .1
        .truncate(little_endian.len() - 24);
    rehash(&mut e);
    dropped(e, "short");
    // A NaN, consistently hashed.
    let mut e = original.clone();
    e.iter_mut().find(|(n, _)| n == "cache/x.f64").unwrap().1[..8]
        .copy_from_slice(&f64::NAN.to_le_bytes());
    rehash(&mut e);
    dropped(e, "non-finite");
    // A vertex count that disagrees with the arrays and the mesh.
    let mut e = original.clone();
    edit_json(&mut e, "cache/state.json", |v| {
        v["vertex_count"] = (state.x.len() + 1).into()
    });
    rehash(&mut e);
    dropped(e, "vertex count");
    // The positions missing altogether.
    let mut e: Vec<_> = original
        .iter()
        .filter(|(n, _)| n != "cache/x.f64")
        .cloned()
        .collect();
    edit_json(&mut e, "manifest.json", |v| {
        v["entries"].as_object_mut().unwrap().remove("cache/x.f64");
    });
    dropped(e, "missing");
}

/// The machine's name as the operating system reports it, not only as the environment says.
fn host_name() -> Option<String> {
    let out = std::process::Command::new("hostname").output().ok()?;
    let name = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (name.len() >= 4).then_some(name)
}

#[test]
fn the_archive_holds_no_host_name() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("host.fcraft");
    project_with_state(dir.path()).save(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    let Some(host) = host_name() else {
        return;
    };
    let short = host.split('.').next().unwrap_or(&host).to_owned();
    for name in [host, short].into_iter().filter(|n| n.len() >= 4) {
        for (entry, data) in entries(&bytes)
            .into_iter()
            .chain([("archive".into(), bytes.clone())])
        {
            assert!(!contains_ci(&data, &name), "{entry} contains the host name");
        }
    }
}

fn synthetic_three_layer_project(dir: &Path, with_third_layer: bool) -> FittingProject {
    use fashioncraft::{
        authoring::{self, Command},
        garment::{
            meshing::MeshingSettings,
            seam::{BoundaryRef, DEFAULT_SEAM_STIFFNESS, SeamSpec, Side},
            template::Placement,
        },
    };
    use glam::{DVec2, DVec3};

    let mut t = GarmentTemplate::two_panel_demo();
    t.version = 2;
    t.name = "synthetic-three-layer".into();
    t.panels.clear();
    t.seams.clear();
    let fabric = t.fabrics[0].id.clone();

    let specs = [
        ("waistband", 0.30, 0.08, DVec3::new(-0.15, 1.35, 0.25)),
        ("skirt", 0.30, 0.16, DVec3::new(-0.15, 1.26, 0.26)),
        ("pleat", 0.15, 0.12, DVec3::new(-0.09, 1.26, 0.27)),
    ];
    for (i, (name, w, h, pos)) in specs.into_iter().enumerate() {
        let edit = authoring::apply(
            &t,
            Command::Polygon {
                points: vec![
                    DVec2::new(0.0, 0.0),
                    DVec2::new(w, 0.0),
                    DVec2::new(w, h),
                    DVec2::new(0.0, h),
                ],
                tangents: vec![],
                meshing: MeshingSettings {
                    target_edge_m: 0.05,
                    ..MeshingSettings::default()
                },
                fabric: fabric.clone(),
                replace: false,
            },
        )
        .unwrap();
        t = edit.template;
        let panel = t.panels.last_mut().unwrap();
        panel.id = name.into();
        panel.name = name.into();
        panel.layout_2d = Some(DVec2::new(i as f64 * 0.45, 0.0));
        panel.placement = Placement {
            translation: pos,
            rotation_degrees: DVec3::ZERO,
        };
    }

    let bref = |panel: &str, edge: &str, range: [f64; 2]| BoundaryRef {
        panel: panel.into(),
        side: Side::Top,
        edge: Some(edge.into()),
        range,
        reversed: false,
    };

    t.seams.push(SeamSpec {
        id: "seam_skirt".into(),
        a: bref("waistband", "edge_3", [0.0, 1.0]),
        a_tail: vec![],
        b: bref("skirt", "edge_1", [0.0, 1.0]),
        b_tail: vec![],
        reverse_b: true,
        allow_ease: false,
        notches: vec![],
        stiffness: DEFAULT_SEAM_STIFFNESS,
    });
    if with_third_layer {
        t.seams.push(SeamSpec {
            id: "seam_pleat".into(),
            a: bref("waistband", "edge_3", [0.2, 0.7]),
            a_tail: vec![],
            b: bref("pleat", "edge_1", [0.0, 1.0]),
            b_tail: vec![],
            reverse_b: true,
            allow_ease: false,
            notches: vec![],
            stiffness: DEFAULT_SEAM_STIFFNESS,
        });
    }

    let mut p = FittingProject::basic(
        fashioncraft::garment::presets::GarmentKind::Tshirt,
        0,
        avatar_in(dir),
    );
    p.template = t;
    p
}

#[test]
fn multilayer_three_layer_fcraft_round_trips_and_invalidates_stale_cache() {
    use fashioncraft::vbd::{VbdSettings, VbdSolver};

    let dir = tempfile::tempdir().unwrap();
    let mut p3 = synthetic_three_layer_project(dir.path(), true);

    // Compile the 3-layer project, confirm multi-layer exclusions/weld_pairs, and step CPU VBD
    // to produce a genuine draped state cache.
    let scene3 = p3.compile().unwrap();
    assert!(
        !scene3.garment.extra_seam_exclusions.is_empty(),
        "3-layer stack must produce compiler-owned extra seam exclusions"
    );
    assert!(
        scene3.garment.seams[0].weld_pairs.is_some(),
        "partial 3rd layer must produce sub-interval weld_pairs on host seam"
    );
    let expected_sig_3 = fitting::mesh_signature(&p3.template, &scene3.garment).unwrap();

    let settings = VbdSettings {
        iterations: 8,
        ..VbdSettings::default()
    };
    let mut solver = VbdSolver::new(
        scene3.garment.clone(),
        Some(&scene3.collider.surface),
        &scene3.state,
    )
    .unwrap();
    let mut draped3 = scene3.state.clone();
    for _ in 0..2 {
        solver.step(&mut draped3, &settings, None).unwrap();
    }
    p3.state = Some(draped3.clone());
    p3.simulation = Some(settings.clone());

    // Save 3-layer .fcraft archive and inspect manifest, project.json, and cache layout.
    let file3 = dir.path().join("three-layer.fcraft");
    p3.save(&file3).unwrap();
    assert_no_legacy_bytes(&file3);
    let bytes3 = fs::read(&file3).unwrap();
    assert_eq!(&bytes3[30..38], b"mimetype");
    assert_eq!(&bytes3[38..70], fcraft::MIMETYPE.as_bytes());

    let raw3 = entries(&bytes3);
    let manifest3: serde_json::Value =
        serde_json::from_slice(&raw3.iter().find(|(n, _)| n == "manifest.json").unwrap().1)
            .unwrap();
    assert_eq!(manifest3["format"], "fashioncraft-project");
    assert_eq!(manifest3["format_version"], 1);
    assert_eq!(manifest3["min_reader_version"], 1);

    let project_json3: serde_json::Value =
        serde_json::from_slice(&raw3.iter().find(|(n, _)| n == "project.json").unwrap().1).unwrap();
    assert!(project_json3["state"].is_null());
    assert!(project_json3["mesh_signature"].is_null());
    assert_eq!(project_json3["template"]["format"], TEMPLATE_FORMAT);
    assert_eq!(project_json3["template"]["version"], 2);
    assert_eq!(
        project_json3["template"]["seams"].as_array().unwrap().len(),
        2
    );

    let state_json3: serde_json::Value = serde_json::from_slice(
        &raw3
            .iter()
            .find(|(n, _)| n == "cache/state.json")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(state_json3["mesh_signature"], expected_sig_3);
    let triangles_entry = &raw3
        .iter()
        .find(|(n, _)| n == "cache/triangles.u32")
        .unwrap()
        .1;
    assert_eq!(
        triangles_entry.len(),
        scene3.garment.mesh.triangles.len() * 3 * 4
    );

    // Reload and verify exact project.json round-trip, mesh_signature match, and bit-identical
    // retained drape cache plus identical multi-layer exclusions/weld_pairs.
    let (loaded3, warnings3) = load_with_warnings(&file3).unwrap();
    assert!(warnings3.is_empty(), "{warnings3:?}");
    assert_eq!(comparable(p3.clone()), comparable(loaded3.clone()));
    assert_eq!(
        loaded3.mesh_signature.as_deref(),
        Some(expected_sig_3.as_str())
    );
    let bits = |v: &[glam::DVec3]| -> Vec<u64> {
        v.iter()
            .flat_map(|q| q.to_array())
            .map(f64::to_bits)
            .collect()
    };
    let loaded_state3 = loaded3.state.as_ref().expect("cached 3-layer state kept");
    assert_eq!(loaded_state3.time.to_bits(), draped3.time.to_bits());
    assert_eq!(bits(&loaded_state3.x), bits(&draped3.x));
    assert_eq!(bits(&loaded_state3.v), bits(&draped3.v));

    let recompiled3 = loaded3.compile().unwrap();
    assert_eq!(bits(&recompiled3.state.x), bits(&draped3.x));
    assert_eq!(
        recompiled3.garment.contact_exclusions().collect::<Vec<_>>(),
        scene3.garment.contact_exclusions().collect::<Vec<_>>()
    );
    assert_eq!(
        recompiled3.garment.extra_seam_exclusions,
        scene3.garment.extra_seam_exclusions
    );
    assert_eq!(
        recompiled3.garment.seams[0].weld_pairs,
        scene3.garment.seams[0].weld_pairs
    );

    // Re-saving the reloaded 3-layer project produces byte-identical .fcraft bytes, and loose JSON
    // conversion keeps the exact same project and cached drape.
    let again3 = dir.path().join("three-layer-again.fcraft");
    loaded3.save(&again3).unwrap();
    assert_eq!(fs::read(&again3).unwrap(), bytes3);

    let loose3 = dir.path().join("three-layer.json");
    loaded3.save(&loose3).unwrap();
    let back_loose = load(&loose3).unwrap();
    assert_eq!(comparable(back_loose.clone()), comparable(p3.clone()));
    assert_eq!(
        bits(&back_loose.compile().unwrap().state.x),
        bits(&draped3.x)
    );

    let expected_warning = "The saved drape was dropped (it was made for a different pattern or mesh); simulate again.";

    // Case A: removing the 3rd layer from project.json invalidates the 3-layer cache with the
    // agreed non-fatal warning while still opening and compiling cleanly as a 2-layer garment.
    let mut removed_layer = raw3.clone();
    edit_json(&mut removed_layer, "project.json", |v| {
        let seams = v["template"]["seams"].as_array_mut().unwrap();
        seams.retain(|s| s["id"] != "seam_pleat");
    });
    rehash(&mut removed_layer);
    let opened_removed = open_bytes(dir.path(), &build(&removed_layer)).unwrap();
    assert!(
        opened_removed.project.state.is_none(),
        "removing 3rd layer must invalidate stale 3-layer cache"
    );
    assert_eq!(opened_removed.warnings, vec![expected_warning]);
    let scene_after_remove = opened_removed.project.compile().unwrap();
    assert!(scene_after_remove.garment.extra_seam_exclusions.is_empty());
    let sig_2 = fitting::mesh_signature(
        &opened_removed.project.template,
        &scene_after_remove.garment,
    )
    .unwrap();
    assert_ne!(sig_2, expected_sig_3);

    // Case B: adding the 3rd layer to a 2-layer project.json invalidates the 2-layer cache with
    // the same agreed warning and compiles cleanly as a 3-layer garment.
    let mut p2 = synthetic_three_layer_project(dir.path(), false);
    let scene2 = p2.compile().unwrap();
    assert!(scene2.garment.extra_seam_exclusions.is_empty());
    let mut solver2 = VbdSolver::new(
        scene2.garment.clone(),
        Some(&scene2.collider.surface),
        &scene2.state,
    )
    .unwrap();
    let mut draped2 = scene2.state.clone();
    solver2.step(&mut draped2, &settings, None).unwrap();
    p2.state = Some(draped2);
    let file2 = dir.path().join("two-layer.fcraft");
    p2.save(&file2).unwrap();
    let (loaded2, warnings2) = load_with_warnings(&file2).unwrap();
    assert!(warnings2.is_empty(), "{warnings2:?}");
    assert!(loaded2.state.is_some());

    let third_seam_json = project_json3["template"]["seams"][1].clone();
    let mut added_layer = entries(&fs::read(&file2).unwrap());
    edit_json(&mut added_layer, "project.json", |v| {
        v["template"]["seams"]
            .as_array_mut()
            .unwrap()
            .push(third_seam_json);
    });
    rehash(&mut added_layer);
    let opened_added = open_bytes(dir.path(), &build(&added_layer)).unwrap();
    assert!(
        opened_added.project.state.is_none(),
        "adding 3rd layer must invalidate stale 2-layer cache"
    );
    assert_eq!(opened_added.warnings, vec![expected_warning]);
    let scene_after_add = opened_added.project.compile().unwrap();
    assert!(!scene_after_add.garment.extra_seam_exclusions.is_empty());
}

#[test]
fn two_layer_projects_keep_identical_fcraft_bytes_and_format_v1() {
    use fashioncraft::authoring::{self, Command, History};

    let dir = tempfile::tempdir().unwrap();
    let avatar = avatar_in(dir.path());

    // 1. Existing two-layer examples save deterministically as format_version 1 /
    //    min_reader_version 1 with zero extra_seam_exclusions and identical re-saved bytes.
    let mut two_layer_templates: Vec<(String, GarmentTemplate)> =
        vec![("two-panel-demo".into(), GarmentTemplate::two_panel_demo())];
    for name in [
        "two-panel",
        "local-ease",
        "tshirt",
        "dress",
        "curved-panels",
        "partial-chain",
    ] {
        let path = manifest_dir()
            .join("examples/templates")
            .join(format!("{name}.json"));
        let template: GarmentTemplate =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        two_layer_templates.push((name.into(), template));
    }

    for (name, template) in two_layer_templates {
        let mut p = FittingProject::basic(
            fashioncraft::garment::presets::GarmentKind::Tshirt,
            0,
            avatar.clone(),
        );
        p.template = template;
        let scene = p.compile().unwrap();
        assert!(
            scene.garment.extra_seam_exclusions.is_empty(),
            "{name}: 2-layer template must have no extra seam exclusions"
        );
        assert!(
            scene.garment.seams.iter().all(|s| s.weld_pairs.is_none()),
            "{name}: 2-layer template must keep weld_pairs == None"
        );
        p.state = Some(scene.state);

        let f1 = dir.path().join(format!("{name}-1.fcraft"));
        let f2 = dir.path().join(format!("{name}-2.fcraft"));
        p.save(&f1).unwrap();
        let b1 = fs::read(&f1).unwrap();
        let raw = entries(&b1);
        let manifest: serde_json::Value =
            serde_json::from_slice(&raw.iter().find(|(n, _)| n == "manifest.json").unwrap().1)
                .unwrap();
        assert_eq!(manifest["format_version"], 1, "{name}");
        assert_eq!(manifest["min_reader_version"], 1, "{name}");

        let (reopened, warnings) = load_with_warnings(&f1).unwrap();
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        reopened.save(&f2).unwrap();
        assert_eq!(
            fs::read(&f2).unwrap(),
            b1,
            "{name}: reopened 2-layer .fcraft must re-save to identical bytes"
        );
    }

    // 2. Adding a 3rd layer and removing/undoing it restores byte-identical 2-layer .fcraft bytes.
    let mut base = synthetic_three_layer_project(dir.path(), false);
    let base_scene = base.compile().unwrap();
    base.state = Some(base_scene.state.clone());
    let f_before = dir.path().join("before-third.fcraft");
    base.save(&f_before).unwrap();
    let bytes_before = fs::read(&f_before).unwrap();

    let mut history = History::default();
    let third_seam = synthetic_three_layer_project(dir.path(), true)
        .template
        .seams
        .pop()
        .unwrap();
    history.record(base.template.clone());
    let added = authoring::apply(
        &base.template,
        Command::Sew {
            a: third_seam.a,
            b: third_seam.b,
            reverse: third_seam.reverse_b,
            ease: third_seam.allow_ease,
        },
    )
    .unwrap();
    let added_seam_id = added.template.seams.last().unwrap().id.clone();
    assert!(
        !added.garment.extra_seam_exclusions.is_empty(),
        "3rd layer must activate multi-layer compilation"
    );

    // Explicit RemoveSeam path.
    let removed = authoring::apply(
        &added.template,
        Command::RemoveSeam {
            seam: added_seam_id,
        },
    )
    .unwrap();
    let mut after_remove = base.clone();
    after_remove.template = removed.template;
    after_remove.state = Some(base_scene.state.clone());
    let f_remove = dir.path().join("after-remove.fcraft");
    after_remove.save(&f_remove).unwrap();
    assert_eq!(fs::read(&f_remove).unwrap(), bytes_before);

    // History undo path.
    let undone = history.restore(&added.template, false).unwrap();
    let mut after_undo = base.clone();
    after_undo.template = undone.template;
    after_undo.state = Some(base_scene.state);
    let f_undo = dir.path().join("after-undo.fcraft");
    after_undo.save(&f_undo).unwrap();
    assert_eq!(fs::read(&f_undo).unwrap(), bytes_before);
}
