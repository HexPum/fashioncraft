# `.fcraft` project archive and FashionCraft file identifiers

Status: **implemented** for the release after 0.2.8. The owner approved the spec on
14 December 2026, with the defaults listed under [Decisions](#decisions). It is not released yet.

This page is the reference for two linked changes:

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
   `template_format()`, which already maps the original upstream ClothCraft template tag.
3. **Saving an old file converts it.** Opening `clothcraft-template` and saving, in place or
   elsewhere, writes `fashioncraft-template`. Opening such a file says so in the status line
   (`fitting::LEGACY_DOCUMENT_WARNING`). The first save over it in the desktop says that older
   builds can no longer open it.
4. **`.fcraft` has no legacy.** A `.fcraft` whose content uses any legacy identifier is invalid
   and is refused with a clear error (see [Errors](#errors)).

User-typed text (piece names, fabric names, notes) is written as typed. The rule covers format
identifiers only.

### Identifier table

| Family | Written from now on | Legacy aliases (read only) | Where |
|---|---|---|---|
| Garment template (`template.format`) | `fashioncraft-template` | `clothcraft-template`, and the original upstream ClothCraft template tag | `garment/template.rs` `TEMPLATE_FORMAT` |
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
- The Recent list on Home strips `.clothcraft` from displayed names when reading. It also
  strips `.fashioncraft` and `.fcraft`.
- Historical fixtures (`tests/fixtures/rewrite/*.json`, `examples/templates/*.json`) and
  historical docs that quote upstream (`docs/exo-contract.md`) are not rewritten.

### `mesh_signature` and the tag change

`mesh_signature` (FNV-1a in `fitting.rs`) hashes the serialized physical template, and the
serialized template includes `format`. Changing `TEMPLATE_FORMAT` therefore changes the
signature of every existing project. Without a fix, every saved drape in an old file would fail
`compile()` with "Stale fitting cache". Files carrying the original upstream ClothCraft template tag already hit this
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
- **Privacy.** FashionCraft adds no OS user name, account ID, machine name, absolute path, save
  timestamp or edit history to any entry. Asset paths in `project.json` are archive-relative
  (`assets/avatar-<fnv64>.obj`). The writer's only identity is
  `writer: {"app": "FashionCraft", "version": "<CARGO_PKG_VERSION>"}`. Assets are stored byte
  for byte, so whatever an imported file carries itself (photo EXIF data, an exporter's header,
  a prop's author field) travels with it; FashionCraft does not strip it.
- The whole archive is built in memory and written through `document::atomic_write`, so a
  failed save preserves the previous file.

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
  `format_version` with an acceptable `min_reader_version` opens; once `.fcraft` is shipped in a
  release, additions of that kind may only be new entries or new manifest keys, never new fields
  inside `project.json`, which stays strict (`deny_unknown_fields`). Pre-release convention: until
  the first release carrying `.fcraft`, optional `#[serde(default, skip_serializing_if = ...)]`
  fields inside `project.json` (such as `FabricProvenance::Measured.measurements` and the five
  archived crossing-seam maps on `ArchivedPieces`) may still be added while `min_reader_version`
  remains `1`; earlier unreleased dev builds reject files containing non-empty values for those
  fields with an `"unknown field"` error, while files where they are empty remain byte-identical
  and pre-fix documents keep opening. Pre-`fix2` legacy files where a deleted partner's panel ID
  was already reused while another piece was archived also open cleanly; restoring the archive
  drops any stale crossing seam whose partner boundary is missing or fails compilation so archived
  pieces are never trapped (though a pre-`fix2` reused ID whose boundary still compiles cleanly
  cannot be distinguished from the original partner without a schema change).
- `writer`, `units` and `axes` are descriptive. Each may be missing, whole or field by field;
  a missing field reads as this build's value (format version 1 has only these units and axes).
- `entries` lists every entry except `mimetype` and `manifest.json`. Roles: `project`, `cache`,
  `cache-view`, `asset`, `preview`. Each entry needs `role`, `bytes` and `sha256`: a listed
  payload without its size and hash cannot be verified, and the manifest is refused. Readers
  ignore unknown manifest keys (top level and inside entries), unknown roles and archive entries
  not listed in `entries`. Unknown entries are still subject to the path and
  size checks, and are never extracted.
- `avatar` is optional (absent when `avatar_removed`). `entry` names the embedded OBJ.
  `bundled` is a hint added when the avatar's bytes equal a model bundled with the app, with
  its id below `assets/` and its SHA-256. It depends on which bundled files the writing
  installation finds, so the same project saved by the same build installed elsewhere can
  differ in this hint and nowhere else.

### `project.json`

`FittingProject` exactly as today (version 1, `deny_unknown_fields`), except:

- `state` and `mesh_signature` are `null`; both live in `cache/`. A `project.json` carrying
  either is refused.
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
  drape was dropped (<reason>); simulate again." Loose `.json` projects follow the same read-time
  rule in `FittingProject::load_with_warnings` (using `signature_matches(..., legacy_tags: true)`,
  leaving the file on disk untouched and leaving `state` untouched if the template fails to
  compile), while `FittingProject::compile()` stays strict on in-memory stale caches.

### `assets/`

- Assets are embedded by default. The writer reuses the existing `document::portable_*`
  naming (`<kind>-<fnv64>.<ext>`). Avatar sidecars (`.arrangement.json`, `.measurements.json`,
  `.look.json`) and look images keep their relative layout below `assets/`.
- **Avatar resolution on open:**
  1. the embedded file `project.json`'s `avatar_path` names, with a valid hash (the manifest's
     `avatar.entry` records the same name for other readers; this reader does not need it);
  2. otherwise `avatar.bundled`, if this app ships a file with that id **and** that SHA-256;
  3. otherwise the existing relink prompt (desktop) or a clear error (CLI/headless).
- This build's writer always embeds, and adds the `bundled` hint when it applies. Writing a
  bundled reference without an embedded copy (a smaller file) is a later, opt-in option.

### `preview.png`

Optional, at most 512 × 512 px, stored. Every writer (desktop, headless, CLI) draws it on the
CPU: the 2D board, each piece's outer outline where it lies, filled with its fabric's colour and
outlined. Holes, internal lines and the 3D drape are not drawn. It is deterministic, so it does
not break reproducible bytes. A corrupt preview is ignored with a warning.

### Fabric `provenance` (new, optional)

`template.fabrics[]` keeps the complete physical `properties`, never just a preset name. Each
fabric may add:

```json
"provenance": {"kind": "preset", "preset": "cotton", "edited": false}
"provenance": {"kind": "measured", "measurement_sha256": "…", "measurements": {"gsm": 150.0, …}, "values_sha256": "…", "edited": true}
"provenance": {"kind": "custom"}
```

- `preset` is set when a fabric is assigned from the library: the fabric panel's preset menu,
  `set_fabric` (headless and desktop) and `garment_spec`.
- `measured` is set by `measure_fabric` (headless and desktop) and by the fabric kit (Apply,
  and a measured fabric file from the library). It stores the measurements themselves
  (`fabric_kit::Measurements`: about thirty numbers from the workshop's tools, no personal data)
  and `measurement_sha256`, the SHA-256 of their canonical JSON. A file received without the
  sender's fabric library still says what was measured, and a later version can refit from it.
- On open, the stored `properties` stay authoritative: nothing is refitted. If the stored
  measurements do not hash to `measurement_sha256`, the file still opens with its values, and
  opening warns once per such fabric (status line and log). `measurements` is optional, so
  provenance written without it (earlier builds of this change) still loads.
- `Measurements` denies unknown fields and is now part of the file format. A field added to it
  later makes this build read that fabric's provenance as unrecognized (below), so a new field
  needs the reader to accept unknown fields there, or a format version bump, to be kept.
- Provenance is read leniently, since it is metadata: fields this build does not know are
  ignored, and a kind it does not know (or a malformed value) loads as unknown provenance with a
  warning naming the fabric. It is never written back, and never refuses the document.
- `custom` is set when values are typed in for a fabric that has no provenance. Typing values
  into a fabric that has one keeps it; `edited` then tells the difference. Picking a preset in
  the fabric panel and then changing values records that preset, `edited` on save, whatever the
  fabric was before. Renaming alone, or
  values that happen to equal a preset, set nothing.
- `Command::Fabric` carries the provenance as `#[serde(skip)]`: agent and session-protocol
  command JSON cannot set it.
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
   10 000 entries, duplicate names (case-insensitive), or an unsafe name. The `zip` crate keeps
   one entry per name, so the reader also counts the records the end-of-central-directory
   record declares and refuses the archive when the crate reports fewer. That record must end
   the file, name one disk, give the same count in both count fields, and carry no ZIP64 marker. Unsafe names are:
   empty, absolute (`/…`, `\…`, `C:…`), containing `\`, NUL, `.` or `..` components or empty
   components, longer than 255 bytes, deeper than 8 levels. A Unix mode marking a symlink or
   anything other than a regular file or directory is also an error.
3. The first entry must be `mimetype`, stored, with the exact contents. Otherwise the file is
   reported as "not a FashionCraft project".
4. Parse `manifest.json` (≤ 4 MiB). Check `format`. Refuse a `min_reader_version` above 1.
5. Every entry that is read must match its declared `bytes` and the central directory's
   uncompressed size. Listed entries that are never read (`cache-view`, unknown roles) are not
   checked. Declared sizes must stay within 512 MiB per entry, 512 MiB for all `asset` entries
   together and 1 GiB in total. Decompression is capped at the declared size plus one byte, so a
   lying header cannot expand without bound. The asset budget is what one open may write to
   disk: avatars, props, textures and takes are tens of megabytes in practice, and since deflate
   expands at most about 1000:1, a crafted archive of half a megabyte reaches the budget and no
   more. Entries are hashed as they stream, so the preview is never held whole in memory.
6. Verify the SHA-256 of `project.json` and every `asset` entry before use. Failure is a
   corrupt-file error naming the entry.
7. Parse `project.json` as a JSON value. Refuse any `format` string anywhere in it that is a
   legacy alias, naming the JSON path. Then deserialize it into `FittingProject` with the
   normal validation.
8. Extract every `asset` entry, checking it as it streams, into a new folder for this open:
   `fashioncraft-open-<random>/` below `open-archives` in FashionCraft's session folder,
   created by `tempfile` with mode 0700 set explicitly on Unix. It is not the OS temporary
   folder, which the OS may clean while the project is still open. A predictable shared folder
   would let another account on the machine prepare it with links. Rewrite path fields to point
   there. Every path field must be a safe `assets/…` name that the manifest lists as an asset.
   The one exception is the avatar, which may instead resolve through `avatar.bundled`, or be
   left for relinking with a warning. Each asset's verified bytes are also kept in memory with
   the opened project (below). If any later step fails, the folder is removed; only an open
   that succeeds keeps it, with a `.in-use` file locked for as long as the project is open.
9. Load the cache under the non-fatal rules above.
10. Return the project and a list of warnings: cache dropped, preview ignored, unknown
    `format_version`.

Opened archives are never modified in place.

Saving an opened archive:

- The opened project holds the verified bytes of every asset it extracted (avatar and its
  sidecars, images, props, recorded take), shared by its copies and freed with the last of them.
  Before any save writes anything (`.fcraft`, JSON with its `.assets` folder, the desktop's
  recovery snapshot, the agent's copies), every extracted file that is missing or no longer
  matches its SHA-256 is written back from those bytes. A save therefore needs neither the
  extracted files nor the source archive. A file is rehashed only when its size or modification
  time changed since it was last found intact.
- A garment started or drafted on an opened project's avatar keeps those bytes and the folder's
  lock: its avatar and props may still live there (`FittingProject::basic_on_avatar_of`).
- Only the files of the extraction folder are restored. An avatar, image or prop the person
  chose after opening lives elsewhere and is saved as it is: the new file wins.
- Memory: the kept bytes equal the archive's asset sizes, within the 512 MiB asset budget of one
  open. Measured on macOS arm64 (debug build, peak resident set size, open then save as
  `.fcraft`): the T-shirt on the mannequin with its simulation state keeps 1.07 MB, and peak
  memory was 12.3 MB against 11.5 MB for the same project opened from JSON. With a 50 MiB board
  image it keeps 53.5 MB (170 MB against 117 MB); with 200 MiB, 211 MB (642 MB against 432 MB).
  No threshold above which bytes stay on disk: it would bring back the dependence on files that
  can disappear, and the asset budget already bounds the cost.

Extraction folders:

- Nothing saved refers to an extraction folder: every save, the recovery snapshot included,
  copies its assets next to itself. A folder is needed only while its project is open.
- The desktop removes, at startup, `fashioncraft-open-*` folders older than three days whose
  `.in-use` lock no open project of any running FashionCraft holds. After a crash the lock is
  free, and the folder may go before or after the recovery snapshot is opened: the snapshot
  carries its own copies. The CLI and the agent server do not clean.

### Errors

Messages name the file and the specific problem. All of them leave the current document
intact (the existing "Open failed; current document retained" path).

| Condition | Message (sketch) |
|---|---|
| Not a ZIP, or truncated | "This .fcraft file is damaged or incomplete." |
| Wrong or missing `mimetype` | "This is not a FashionCraft project archive." |
| Legacy identifier inside | "This .fcraft file uses a legacy identifier at template.format. FashionCraft archives must use FashionCraft identifiers." The field is named; the value is not echoed. |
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
  first, the default, then "FashionCraft archive (.fcraft)". Ctrl+S on a document opened from or
  saved as `.fcraft` keeps writing `.fcraft` to that path. Open warnings (cache dropped, avatar
  missing, older file) are appended to the status line. Recovery snapshots stay loose JSON in
  the output folder. The default save name is `garment.fashioncraft.json`.
- **Agent tool.** `save_project` writes `.fcraft` when the requested name ends in `.fcraft`
  (any case), otherwise `.json` as before. The Assistant's permission card shows the same
  file name. The tool description says so.

### Dependencies

`Cargo.lock` has no ZIP or SHA-256 crate today. `flate2` (MIT/Apache-2.0) and `crc32fast`
(MIT/Apache-2.0) are already core dependencies, through `png`. `ring` is present only through
`ureq` in the desktop feature, so it cannot serve the CPU core.

Added, both non-optional so the `--no-default-features` CPU build and tests have them (licenses
read from each crate's manifest in the local registry):

| Crate | License | Features | New transitive crates |
|---|---|---|---|
| `zip` 8.x | MIT | `default-features = false, features = ["deflate-flate2"]` | `typed-path` (MIT/Apache-2.0); `indexmap`, `memchr`, `flate2`, `crc32fast` already present |
| `sha2` 0.10 | MIT OR Apache-2.0 | default | `digest`, `block-buffer`, `crypto-common`, `generic-array`, `typenum`, `cpufeatures` (all MIT/Apache-2.0) |

`generic-array` is MIT only; the others are MIT OR Apache-2.0. The `zip` crate is used only as a
container codec. Every safety check in the reader algorithm is enforced by FashionCraft's own
code, not delegated to the crate.

One existing line changed because of the new crates: `garment/svg_import.rs` called
`e.as_ref()` on a quick-xml text event. With the new crates in the tree that call became
ambiguous, so it now reads `e.iter()`, the same bytes through `Deref`.

### Tests (CPU only, default suite)

- Every historical fixture (`tests/fixtures/rewrite/*.json`, `examples/templates/*.json`), each
  legacy template tag, a legacy pose file, a legacy clipboard and an upstream ClothCraft
  project JSON still load. The upstream fixture is generated once with upstream's own CLI at
  `erythrofr/ClothCraft@6e5bab1`; if that fails, it is hand-written and labelled as such. A new
  small fixture saved by the tagged v0.2.8 build *with a cached state* proves its drape still
  verifies (legacy signature). Fixture provenance goes in a README next to them; historical
  fixtures are not rewritten.
- Saving each of them as loose JSON and as `.fcraft` produces no `clothcraft` and no
  bytes of the original upstream tag, case-insensitive. This applies to the raw archive, every decompressed entry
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

The tests live in `tests/fcraft.rs`, with fixtures in `tests/fixtures/legacy-projects` (see
its README), plus alias tests in `tests/session_protocol.rs`, `tests/documents.rs`,
`tests/agent.rs` and the presentation test in `src/atelier/stage_settings.rs`. Upstream
ClothCraft at `6e5bab1` turned out to write the original upstream ClothCraft template tag, so
that fixture is a genuine file with that tag. The checks run are recorded in `docs/handoff.md`.

### Known limits of this version

- Projects saved by this version do not open in FashionCraft ≤ 0.2.8 or in ClothCraft.
- An opened archive's assets stay in memory as long as the project is open (1 MB for a
  typical project, at most the 512 MiB asset budget), and through any garment started from it,
  even one that no longer uses them, until another project is opened.
- Extracted files removed while a project is open come back at its next save. Until then,
  anything that reads them (recompiling with the avatar) fails with the missing file's name.
- Every extracted file that is missing or changed is put back before a save, also one the project
  no longer uses. If one is and the session folder cannot be written (a full or read-only disk),
  the save fails with a message even when that file is not needed; the previous file is untouched.
- An extracted file edited in another program while the project is open is put back as it was at
  the next save, the automatic recovery snapshot included. To change an avatar, image or prop,
  save the edited copy outside the session folder and choose it in FashionCraft.
- A deflate bomb is bounded by the 512 MiB asset budget of one open, not by a compression-ratio
  limit.
- No in-place partial update: every save rewrites the whole archive.
- No digital signature. SHA-256 detects corruption, not tampering by someone who also edits the
  manifest.
- Large recorded takes are embedded whole; there is no external-reference option yet.

## Decisions

Approved by the owner on 14 December 2026:

1. `.fcraft` is a Save As option. JSON stays the default for new documents until the owner
   decides otherwise.
2. The session protocol is `fashioncraft.authoring`. `clothcraft.authoring` is accepted in
   requests. External clients that check the reply's `protocol` must update.
3. Converting an old file is announced in the status line when it opens and on the first save
   over it, plus the release note. There is no confirmation dialog.
4. The `zip` and `sha2` crates.
5. A `measured` fabric stores its measurements as well as `measurement_sha256` and
   `values_sha256`. The owner first approved hashes only, then handed the decision to the
   orchestrator, who chose to store the inputs: provenance denies unknown fields, so adding them
   after a release would break older readers; the measurements carry no personal data; a bare
   hash means nothing without the sender's fabric library; and keeping the inputs allows a refit
   when `fabric_kit::fit` improves.

## Release notes draft

> **New: `.fcraft` project files.** File › Save As can now save a project as one `.fcraft` file
> instead of a `.json` file plus its `.assets` folder. It carries the avatar, images, props and
> the saved drape, and checks every part with SHA-256 when it opens. FashionCraft adds no user
> name, folder path or save time to it. It is an ordinary ZIP file. JSON stays the default.
>
> **Projects are now saved with FashionCraft identifiers.** Files from earlier versions and from
> ClothCraft still open, saved drape included. Once saved by this version, a project no longer
> opens in FashionCraft 0.2.8 or earlier, or in ClothCraft. Keep a copy if you still need an
> older build. The same goes for pose files and copied pieces.
>
> Fabrics now remember where their values came from (a preset, a measurement, or typed in), and
> whether they were changed since.
