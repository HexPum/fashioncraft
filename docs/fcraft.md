# `.fcraft` project archive and FashionCraft file identifiers

Status: **proposal awaiting the owner's approval** (14 December 2026). Nothing below is
implemented yet. Once approved, this page becomes the format reference and the "Status" line
changes to the version that ships it.

This page specifies two linked changes:

- **A. Naming.** Every file FashionCraft writes from now on uses FashionCraft identifiers.
  Old ClothCraft-era identifiers are read only as legacy aliases.
- **B. `.fcraft`.** A single-file ZIP project archive, offered under Save As next to the existing
  loose JSON project.

FashionCraft is an MIT fork of [ClothCraft](https://github.com/erythrofr/ClothCraft). That
credit stays in `LICENSE`, `README.md`, the About text and source comments. This page only
changes machine identifiers inside written files.

## A. Naming rule

1. **New files are FashionCraft only.** Everything written from now on uses `fashioncraft-*`
   identifiers. This covers loose `.json` projects, `.fcraft`, template JSON, pose files, the
   pattern clipboard, issue reports, sewing audits, production metrics and presentation
   snapshots. No code path writes a legacy identifier.
2. **Old files keep opening.** Legacy identifiers are accepted only when *reading* loose JSON
   projects, template JSON, pose files, presentation snapshots and clipboard text. Each family
   keeps all its legacy tags in one alias list next to its current constant, and the
   deserializer maps an alias to the current tag. This generalizes today's
   `template_format()`, which already maps `marvelous-cloth-template`.
3. **Saving an old file converts it.** Opening `clothcraft-template` and saving, in place or
   elsewhere, writes `fashioncraft-template`.
4. **`.fcraft` has no legacy.** A `.fcraft` whose content uses any legacy identifier is invalid
   and is refused with a clear error (see [Errors](#errors)).

User-typed text (piece names, fabric names, notes) is written as typed. The rule covers format
identifiers only.

### Identifier table

| Family | Written from now on | Legacy aliases (read only) | Where |
|---|---|---|---|
| Garment template (`template.format`) | `fashioncraft-template` | `clothcraft-template`, `marvelous-cloth-template` | `garment/template.rs` `TEMPLATE_FORMAT` |
| Pattern clipboard, also stored inside `template.archive[].pieces` | `fashioncraft-pattern-clipboard` | `clothcraft-pattern-clipboard` | `authoring/clipboard.rs` |
| Pose file | `fashioncraft-pose` | `clothcraft-pose` | `avatar_rig.rs` `POSE_FILE_FORMAT` |
| Presentation snapshot `lighting` (`presentation.json`) | `fashioncraft-directional-v2` | `clothcraft-directional-v2`; `clothcraft-fixed-v1` stays the v1 legacy lighting | `atelier/stage_settings.rs` |
| Issue report `format` | `fashioncraft-issue-report` | none (write-only) | `issue_report.rs` |
| Issue report project file name | `project.fashioncraft.json` | `project.clothcraft.json` is not looked for | `issue_report.rs`, `authoring_smoke.rs` |
| Sewing audit `format` | `fashioncraft-sewing-audit` | none (write-only) | `garment/seam/audit.rs` |
| Production metrics `format` | `fashioncraft-net-material-metrics` | none (write-only) | `garment/production_metrics.rs` |
| Session protocol `protocol` (stdin/stdout JSON lines) | `fashioncraft.authoring` | `clothcraft.authoring` accepted in requests; replies always say `fashioncraft.authoring` | `session_protocol.rs`, `scripts/check-packaged-session.py`, `scripts/package-windows.ps1` |
| `.fcraft` `mimetype` / manifest `format` | `application/vnd.fashioncraft+zip` / `fashioncraft-project` | none, ever | new `src/fcraft.rs` |

The Windows packaging script and the packaged-session check script currently send and expect
`clothcraft.authoring`. They change with this task, so the packaged checks keep passing.

Internal names that never reach a file and are renamed (no compatibility impact):

| Name | Kind | New |
|---|---|---|
| `clothcraft-session-` | temp-dir prefix | `fashioncraft-session-` |
| `clothcraft.avatar-diagnostics` | egui id | `fashioncraft.avatar-diagnostics` |
| `clothcraft.final-diagnostics-pending` | egui id | `fashioncraft.final-diagnostics-pending` |
| `clothcraft-test-widget-registry` | egui id (test harness) | `fashioncraft-test-widget-registry` |
| `clothcraft.svg-smoke.targets` / `.wanted` | egui ids (smoke) | `fashioncraft.svg-smoke.*` |
| `garment.clothcraft.json` | default Save As file name | `garment.fashioncraft.json` |
| `appearance-acceptance.clothcraft.json`, `isolated-appearance.clothcraft.json`, `imported.clothcraft` | smoke/test output file names | `*.fashioncraft.json`, `imported.fashioncraft` |

Kept on purpose, with reasons:

- `b"clothcraft-avatar-v1"` in `avatar/diagnostics.rs` is a hash salt. The string never appears
  in any file; only the resulting hex fingerprint is reported. Changing it would change every
  avatar fingerprint for no user-visible gain.
- `CLOTHCRAFT_*` environment variables are inputs, not written. Renaming them would break
  `scripts/physics-lab.ps1` and existing developer habits. Candidate for a separate cleanup
  that accepts both names.
- Credits: "built on ClothCraft by erythrofr and contributors" (UI and its translations),
  `Cargo.toml` authors, `template_catalog.rs` source attribution and links to the
  upstream repository. These are attribution, which the owner wants kept.
- The Recent list on Home strips `.clothcraft` from displayed names. It also strips
  `.fashioncraft` and `.fcraft`.
- Historical fixtures (`tests/fixtures/rewrite/*.json`, `examples/templates/*.json`) and
  historical docs that quote upstream (`docs/exo-contract.md`) are not rewritten.

### `mesh_signature` and the tag change

`mesh_signature` (FNV-1a in `fitting.rs`) hashes the serialized physical template, and the
serialized template includes `format`. Changing `TEMPLATE_FORMAT` therefore changes the
signature of every existing project. Without a fix, every saved drape in an old file would fail
`compile()` with "Stale fitting cache". Files tagged `marvelous-cloth-template` already hit this
today, because the alias is mapped before the signature is recomputed.

Fix:

- New saves sign with `format = TEMPLATE_FORMAT`.
- When a **loose JSON** project is verified, the stored signature is accepted if it equals the
  signature computed with `format` set to the current tag or to any template legacy alias. At
  most three hashes are computed, and only on a mismatch.
- Inside `.fcraft`, only the current tag is accepted.
- The new optional fabric `provenance` (below) is cleared from the physical template before
  hashing, like `fabric_appearance`, so provenance edits never invalidate a drape.

### Consequence for older builds (owner review)

FashionCraft 0.2.8 and earlier, and upstream ClothCraft, check
`self.format != "clothcraft-template"` in `GarmentTemplate::validate`. They **reject every
project and template saved by the new version** with "Unsupported garment template
format/version". Saving an old project in place converts it, after which older builds can no
longer open that file either. The release notes must say this plainly. Proposed text:

> Projects are now saved with FashionCraft identifiers. Files from earlier versions and from
> ClothCraft still open. Once saved by this version, a project no longer opens in FashionCraft
> 0.2.8 or earlier, or in ClothCraft. Keep a copy if you still need an older build.

## B. `.fcraft` archive

A `.fcraft` file is a standard ZIP file (APPNOTE 6.3.x subset; no ZIP64, encryption or
multi-disk). Renaming it to `.zip` lets any archive tool show its contents.

```
name.fcraft
├── mimetype              first entry, stored, exactly "application/vnd.fashioncraft+zip" (32 bytes)
├── manifest.json         format, versions, units, axes, every other entry with role/bytes/SHA-256
├── project.json          FittingProject without state and mesh_signature; asset paths archive-relative
├── cache/
│   ├── state.json        mesh_signature, time, vertex count, array descriptors
│   ├── x.f64             positions, float64 little-endian, n × 3, m
│   ├── v.f64             velocities, float64 little-endian, n × 3, m/s
│   └── triangles.u32     optional: compiled triangles, u32 little-endian, t × 3 (viewers only)
├── assets/               avatar OBJ and sidecars, images, props, takes, look images
└── preview.png           optional thumbnail, stored, not recompressed
```

### Writer rules

- `mimetype` is the first entry, written stored (method 0), with no extra field, so the type
  is recognizable at byte offset 38 without decompression.
- `preview.png` and other already-compressed assets (`.png`, `.jpg`, `.jpeg`) are stored. Every
  other entry is deflated.
- **Reproducible bytes.** Entry order is fixed (mimetype, manifest.json, project.json, cache/…,
  assets/… sorted bytewise, preview.png). Every entry gets the DOS timestamp
  1980-01-01 00:00:00, permissions `0644`, no extra fields (no extended timestamps, no uid/gid)
  and no archive or entry comment. Saving the same project twice with the same build gives
  identical bytes.
- No directory entries are written.
- **Privacy.** No OS user name, account ID, machine name, absolute path, save timestamp or
  edit history in any entry. Asset paths in `project.json` are archive-relative
  (`assets/avatar-<fnv64>.obj`). The writer's only identity is
  `writer: {"app": "FashionCraft", "version": "<CARGO_PKG_VERSION>"}`.
- The whole archive is written through `document::atomic_write`, so a failed save preserves the
  previous file.

### `manifest.json`

```json
{
  "format": "fashioncraft-project",
  "format_version": 1,
  "min_reader_version": 1,
  "writer": {"app": "FashionCraft", "version": "0.2.9"},
  "units": {"length": "m", "mass": "kg", "time": "s", "angle": "deg"},
  "axes": {
    "board_2d": "material (u, v) in metres; u to the right, v displayed downward",
    "world_3d": "right-handed, metres, +y up, gravity along -y, the avatar faces +z"
  },
  "avatar": {
    "entry": "assets/avatar-0b608be0e065e72c.obj",
    "bundled": {"id": "makehuman/mannequin.obj", "sha256": "…"}
  },
  "entries": {
    "project.json":     {"role": "project",    "bytes": 5167,  "sha256": "…"},
    "cache/state.json": {"role": "cache",      "bytes": 336,   "sha256": "…"},
    "cache/x.f64":      {"role": "cache",      "bytes": 43728, "sha256": "…"},
    "cache/v.f64":      {"role": "cache",      "bytes": 43728, "sha256": "…"},
    "cache/triangles.u32": {"role": "cache-view", "bytes": 42000, "sha256": "…"},
    "assets/avatar-0b608be0e065e72c.obj": {"role": "asset", "bytes": 1025419, "sha256": "…"},
    "preview.png":      {"role": "preview",    "bytes": 2934,  "sha256": "…"}
  }
}
```

Axes, as checked in the code:

- 2D: `PolygonPattern.points` are counterclockwise in the numerical (u, v) plane and v is
  displayed downward (`garment/polygon.rs`). `BoardBackground` says v grows downward.
- 3D: a panel's local point is `(u, -v, 0)` (`template.rs`, `Placement`). Gravity defaults to
  `(0, -9.81, 0)` (`solver.rs`, `vbd.rs`). The 0° saved view looks at the front from +z
  (`SavedView`). glam rotations are right-handed.

The units are the base units. Derived units (density kg/m², stiffness N/m, bending N·m) are
documented in [fabrics.md](fabrics.md) and are unchanged. Some fields carry explicit
suffixes (`*_m`, `*_degrees`, `time_s`); their names win over the manifest defaults.

Manifest fields:

- `format` must be `fashioncraft-project`.
- `format_version` is the version the writer wrote.
- `min_reader_version` is the oldest reader version that can open the archive correctly. This
  build's reader version is **1**. A larger `min_reader_version` is refused. A larger
  `format_version` with an acceptable `min_reader_version` opens; additions of that kind may
  only be new entries or new manifest keys, never new fields inside `project.json`, which stays
  strict (`deny_unknown_fields`).
- `entries` lists every entry except `mimetype` and `manifest.json`. Roles: `project`, `cache`,
  `cache-view`, `asset`, `preview`. Readers ignore unknown manifest keys, unknown roles and
  archive entries not listed in `entries`. Unknown entries are still subject to the path and
  size checks, and are never extracted.
- `avatar` is optional (absent when `avatar_removed`). `entry` names the embedded OBJ.
  `bundled` is a hint added when the avatar's bytes equal a model bundled with the app, with
  its id below `assets/` and its SHA-256.

### `project.json`

`FittingProject` exactly as today (version 1, `deny_unknown_fields`), except:

- `state` is `null` and `mesh_signature` is absent; both live in `cache/`.
- Every path field (`avatar_path`, `board_background.path`, `image_assets[].path`,
  `scene_objects[].path`, `animation_take.path`) is a relative path starting with `assets/`.
  An absolute path, `..`, or a path not listed in `entries` is invalid.
- `template.format` is `fashioncraft-template`. Every nested `format` string (archived pieces'
  clipboards and their templates) uses its current FashionCraft tag.

No schema restructuring happens beyond names. These are recorded as candidates for a future
versioned migration and are **not** changed here:

- `BoundaryRef.side` coexists with named polygon `edge` references.
- `pattern.nx` / `pattern.ny` remain on rectangle panels (template v1 legacy).
- Separate `solver` (Newton reference) and `simulation` (VBD) settings blocks.
- `FittingProject.version` stays 1. The new template tag is what tells old and new files apart.

### `cache/`

`cache/state.json`:

```json
{
  "mesh_signature": "3f1c…16 hex…",
  "time_s": 1.25,
  "vertex_count": 1822,
  "arrays": {
    "x": {"entry": "cache/x.f64", "dtype": "f64le", "shape": [1822, 3], "unit": "m"},
    "v": {"entry": "cache/v.f64", "dtype": "f64le", "shape": [1822, 3], "unit": "m/s"},
    "triangles": {"entry": "cache/triangles.u32", "dtype": "u32le", "shape": [3540, 3]}
  }
}
```

- `x` and `v` are raw IEEE-754 binary64 little-endian, row-major `[x, y, z]` per vertex, so a
  reopened state is bit-identical. `time_s` relies on `serde_json/float_roundtrip`, which the
  crate already enables.
- `triangles` is a derived, non-authoritative convenience for lightweight viewers. FashionCraft
  never reads it back. Editable references stay boundary IDs and material coordinates.
- **A cache problem is never fatal.** If any cache entry is missing, fails its hash, has a
  length different from its shape, holds non-finite values, has a `vertex_count` different from
  the compiled mesh, or has a `mesh_signature` different from the signature recomputed with the
  current tag, the reader drops the cache (`state = None`). It reports one warning: "The saved
  drape did not match this pattern and was dropped; simulate again."

### `assets/`

- Assets are embedded by default. The writer reuses the existing `document::portable_*`
  naming (`<kind>-<fnv64>.<ext>`). Avatar sidecars (`.arrangement.json`, `.measurements.json`,
  `.look.json`) and look images keep their relative layout below `assets/`.
- **Avatar resolution on open:**
  1. embedded `avatar.entry` with a valid hash;
  2. otherwise `avatar.bundled`, if this app ships a file with that id **and** that SHA-256;
  3. otherwise the existing relink prompt (desktop) or a clear error (CLI/headless).
- This build's writer always embeds, and adds the `bundled` hint when it applies. Writing a
  bundled reference without an embedded copy (a smaller file) is a later, opt-in option.

### `preview.png`

Optional, at most 512 × 512 px, stored. The desktop writes a thumbnail of the current 3D view
when one is available. Headless and CLI saves omit it in this version. A missing or corrupt
preview is ignored with a warning.

### Fabric `provenance` (new, optional)

`template.fabrics[]` keeps the complete physical `properties`, never just a preset name. Each
fabric may add:

```json
"provenance": {"kind": "preset", "preset": "cotton", "edited": false}
"provenance": {"kind": "measured", "measurement_sha256": "…", "edited": true}
"provenance": {"kind": "custom"}
```

- `preset` is set when a fabric is assigned from the library (fabric UI, `set_fabric`).
- `measured` is set by `measure_fabric`. `measurement_sha256` is the SHA-256 of the canonical
  JSON of that tool's input measurements; the measurements themselves are not stored.
- `custom` is set when values are typed in for a fabric that has no provenance.
- `edited` is derived at save time, not tracked per edit. For `preset`, it is true when the
  properties differ from that preset's current values. For `measured`, it is true when they
  differ from the values the fit produced, recorded as `values_sha256` inside the provenance at
  measure time.
- An absent `provenance` means unknown, which is the case for every older file. Nothing is
  inferred.
- Provenance is metadata. It is excluded from `mesh_signature` and never read by physics.
- Fibre composition, if ever added, is descriptive metadata next to provenance and separate from
  physics. It is not part of this task.

`provenance` lives on the `Fabric` struct, so loose JSON gets it too.

### Reader algorithm

1. Read the file size. Refuse it if it is larger than 2 GiB.
2. Read the central directory. Any of the following is an error: no end-of-central-directory
   record (truncated), encrypted entries, compression other than stored or deflate, more than
   10 000 entries, duplicate names (case-insensitive), or an unsafe name. Unsafe names are:
   empty, absolute (`/…`, `\…`, `C:…`), containing `\`, NUL, `.` or `..` components or empty
   components, longer than 255 bytes, deeper than 8 levels. A Unix mode marking a symlink or
   anything other than a regular file or directory is also an error.
3. The first entry must be `mimetype`, stored, with the exact contents. Otherwise the file is
   reported as "not a FashionCraft project".
4. Parse `manifest.json` (≤ 4 MiB). Check `format`. Refuse a `min_reader_version` above 1.
5. Every manifest entry's declared `bytes` must match the central directory's uncompressed
   size. Declared sizes must stay within 1 GiB per entry and 2 GiB in total. Decompression is
   capped at the declared size plus one byte, so a lying header cannot expand without bound.
6. Verify the SHA-256 of `project.json` and every `asset` entry before use. Failure is a
   corrupt-file error naming the entry.
7. Parse `project.json` as a JSON value. Refuse any `format` string anywhere in it that is a
   legacy alias, naming the JSON path. Then deserialize it into `FittingProject` with the
   normal validation.
8. Extract assets into a content-addressed directory,
   `document::temp_dir()/fashioncraft-open/<first 16 hex of SHA-256(manifest.json)>/`. Files are
   re-verified on reuse and re-extracted on mismatch. Rewrite path fields to point there.
9. Load the cache under the non-fatal rules above.
10. Return the project and a list of warnings: cache dropped, preview ignored, unknown
    `format_version`.

Opened archives are never modified in place.

### Errors

Messages name the file and the specific problem. All of them leave the current document
intact (the existing "Open failed; current document retained" path).

| Condition | Message (sketch) |
|---|---|
| Not a ZIP, or truncated | "This .fcraft file is damaged or incomplete." |
| Wrong or missing `mimetype` | "This is not a FashionCraft project archive." |
| Legacy identifier inside | "This .fcraft file uses the legacy identifier "clothcraft-template" at template.format. FashionCraft archives must use FashionCraft identifiers." |
| Hash mismatch on project/asset | "assets/avatar-….obj is corrupt: its SHA-256 does not match the manifest." |
| Newer `min_reader_version` | "This project needs a newer FashionCraft (archive reader 2). This version reads archive format 1." |
| Unsafe entry / symlink | "Unsafe entry "../x" in the archive; nothing was extracted." |
| Too large / too many entries | "The archive exceeds FashionCraft's limits (…)." |

### Integration

- `FittingProject::load(path)` and `save(path)` dispatch on the extension: `.fcraft`
  (case-insensitive) uses `src/fcraft.rs`, anything else uses JSON as today. The CLI
  (`cloth-fit --project`), `fashioncraft <path>`, headless `open` and the desktop all accept
  `.fcraft` without further changes. A `load_with_warnings` variant returns the warnings for
  the desktop status line.
- **Save path.** `save` runs the existing JSON save into a private staging directory, so all
  validation and asset copying (`portable_*`, sidecars, look images) stays in one place. It
  then repacks: state moves to `cache/`, `<name>.assets/` paths become `assets/`, and the
  manifest and hashes are added. The ZIP is written with one `atomic_write`.
- **Desktop.** Open accepts `.json` and `.fcraft`. Save As offers "FashionCraft project (.json)"
  first, the current default, then "FashionCraft archive (.fcraft)". Ctrl+S on a document opened
  from or saved as `.fcraft` keeps writing `.fcraft` to that path. Whether `.fcraft` becomes the
  default for new documents is the owner's open decision, so the default stays JSON. Recovery
  snapshots stay loose JSON in the output folder.
- **Agent tool.** `save_project` writes `.fcraft` when the requested name ends in `.fcraft`,
  otherwise `.json` as today. The tool description gains one sentence saying so.

### Dependencies

`Cargo.lock` has no ZIP or SHA-256 crate today. `flate2` (MIT/Apache-2.0) and `crc32fast`
(MIT/Apache-2.0) are already core dependencies, through `png`. `ring` is present only through
`ureq` in the desktop feature, so it cannot serve the CPU core.

Proposed additions, both non-optional so the `--no-default-features` CPU build and tests have
them:

| Crate | License | Features | New transitive crates |
|---|---|---|---|
| `zip` 8.x | MIT | `default-features = false, features = ["deflate-flate2"]` | `typed-path` (MIT/Apache-2.0); `indexmap`, `memchr`, `flate2`, `crc32fast` already present |
| `sha2` 0.10 | MIT OR Apache-2.0 | default | `digest`, `block-buffer`, `crypto-common`, `generic-array`, `typenum`, `cpufeatures` (all MIT/Apache-2.0) |

The `zip` crate is used only as a container codec. Every safety check in the reader algorithm
is enforced by FashionCraft's own code, not delegated to the crate. The alternative is a
restricted in-house ZIP reader/writer on `flate2` + `crc32fast` (about 400 lines, no new
container dependency, more to review). The recommendation is the crate.

### Tests (CPU only, default suite)

- Every historical fixture (`tests/fixtures/rewrite/*.json`, `examples/templates/*.json`), each
  legacy template tag, a legacy pose file, a legacy clipboard and an upstream ClothCraft
  project JSON still load. The upstream fixture is generated once with upstream's own CLI at
  `erythrofr/ClothCraft@6e5bab1`; if that fails, it is hand-written and labelled as such. A new
  small fixture saved by the tagged v0.2.8 build *with a cached state* proves its drape still
  verifies (legacy signature). Fixture provenance goes in a README next to them; historical
  fixtures are not rewritten.
- Saving each of them as loose JSON and as `.fcraft` produces no `clothcraft` and no
  `marvelous` bytes, case-insensitive. This applies to the raw archive, every decompressed entry
  and the `.assets` folder.
- A `.fcraft` with a legacy tag (top-level template, and nested inside an archived clipboard) is
  refused with the clear error.
- `.fcraft` round trip: equal `FittingProject` (compared as canonical JSON) and bit-identical
  `x`, `v`, `time`. Saving twice gives identical archive bytes.
- An archive without `cache/` opens with `state = None`. A corrupted project/asset entry is a
  clear error. A corrupted cache entry, or a mismatched `mesh_signature`, drops the cache with
  a warning.
- Refusals: `../` (zip-slip), absolute, backslash, symlink, duplicate-name, oversize-declared
  and too-many-entries archives; a newer `min_reader_version`; a missing or wrong `mimetype`; a
  truncated file. Unknown entries and unknown manifest keys are ignored.
- No entry contains an absolute path, the OS user name (`$USER` / `$USERNAME`), the home
  directory or the machine name.
- Existing tests that assert `clothcraft-template` (for example `tests/documents.rs`) are
  updated to the new tag plus alias behaviour.

Checks reported with observed results: `cargo build --locked -j 2`, then the steps of
`scripts/check-cpu.ps1` (fmt, `cargo test --no-default-features -- --test-threads=2`, CPU
clippy, template validation). PowerShell is not installed on the macOS development machine, so
those steps run as the same commands directly.

### Known limits of this version

- Projects saved by this version do not open in FashionCraft ≤ 0.2.8 or in ClothCraft.
- Assets extracted from an open `.fcraft` live in the temp folder. If the OS cleans them while
  the document is open, Save reports the missing file; reopening fixes it.
- No in-place partial update: every save rewrites the whole archive.
- No digital signature. SHA-256 detects corruption, not tampering by someone who also edits the
  manifest.
- Large recorded takes are embedded whole; there is no external-reference option yet.

## Open decisions for the owner

1. Is `.fcraft` the default on Save for new documents, or Save As only (assumed: Save As only)?
2. Renaming the session protocol to `fashioncraft.authoring` with the old name accepted in
   requests (assumed: yes, as in the table). External clients that check the reply's
   `protocol` must update.
3. When an old file is saved in place for the first time, is the release note plus a status
   line ("Saved in the FashionCraft 0.2.9 format; 0.2.8 and earlier cannot open it") enough
   (assumed), or should a confirmation dialog appear?
4. Approve the `zip` + `sha2` crates, or prefer the in-house ZIP subset.
5. Provenance `measured`: hash only (assumed), or embed the measurement inputs in the project.
