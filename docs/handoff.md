# Repository handoff

## v0.2.9 crossing lines, Step 5 third correction (`t3/v029-crossing-lines`) — 16 December 2026

Third follow-up correction commit on `t3/v029-crossing-lines` on top of `4041f9b` (from `v029-base` `71da698`), replacing the dead `boundaries_match_legacy` check with the owner's panel-level OGC fallback rule + single order-independent garment-level legacy retry, and addressing both low findings from `review-v029-b5d.md`, without touching serialized formats, stale-cache handling, the double-back rule, the symmetric corridor filter, projection guards, or any test existing on `71da698`:

- **Panel-level OGC fallback rule + single garment-level legacy retry (`src/garment/meshing.rs`, `src/garment/polygon.rs`, `src/garment/template.rs`, `docs/meshing.md`):**
  - Removed `boundaries_match_legacy` (along with its private helpers `chain_length` and `point_on_chain_distance`) from `src/garment/meshing.rs` and added `pub(crate) fn triangulate_validated_with_ogc_fallback(..., allow_ogc_arrangement_rescue: bool) -> Result<(TriangulatedContour, bool), String>` (with `triangulate_validated` delegating with `true`) and `PolygonPattern::build_with_ogc_fallback(&self, m, allow_ogc_arrangement_rescue) -> Result<(MeshedPolygon, bool), String>` (with `PolygonPattern::build` delegating with `true`).
  - **Panel level** (`validate_geometry`, `grading::apply::check`, `triangulate_domain`, `PolygonPattern::build`): on `LegacyDisjointWithFallback`, if the legacy mesh compiles (`area > 1e-14 m²`) and passes OGC (`!has_ogc_degenerate_triangle`), return it unchanged (`used_ogc_fallback = false`); otherwise try `PlanarArrangement::build` + `triangulate_arrangement` and use it if it succeeds (`used_ogc_fallback = true`, 0 OGC-refused triangles); otherwise keep the unmodified legacy mesh (`used_ogc_fallback = false`, preserving `near-miss:0.4um-0.5deg` and unsnapped sliver panels bit-identically to `71da698`). When legacy meshing itself fails (`Err` or `area <= 1e-14 m²`), arrangement (or its error) still takes over unconditionally (`used_ogc_fallback = false`).
  - **Garment level** (`GarmentTemplate::compile` / `compile_with_mesh_budget` via private `compile_with_mesh_budget_pass`): compile with panel rule (`allow_ogc_arrangement_rescue = true`). If compilation fails AND at least one panel switched to arrangement solely because OGC refused its legacy mesh (`any_ogc_fallback == true`), compile once more for the whole garment with `allow_ogc_arrangement_rescue = false` (legacy mesh for **all** such panels). If the retry succeeds, use it (preserving `!allow_ease` seams and every garment that compiled on `71da698`, order-independently across every panel and seam permutation); if both passes fail, return the second (legacy/`71da698`) error. Panels whose legacy mesh OGC accepts remain bit-identical, with zero retry or extra cost on garments without OGC-refused panels.
  - **Saved-state `mesh_signature` under garment-level retry:** `FittingProject::save_json` / `fcraft::save` sign the final `CompiledGarment` returned by `template.compile()`. When the garment-level retry is used, the stored `mesh_signature` is the signature of `template` + the retry (legacy) mesh (matching `71da698` bit-for-bit); reloading `.json` or `.fcraft` deterministically takes the same retry path and preserves `state` and `mesh_signature` with zero warnings. When a garment is newly rescued via arrangement without retry, a legacy-signed saved state is dropped cleanly at read time following the decided cache rule.
  - **Measured OGC-refused probe rescue counts (`tests/crossing_lines.rs::ogc_refused_probe_rescue_coverage`):**
    - Worker 22 OGC-refused probes: **`21 / 22` rescued** (`mac2:1.2um` + all `20` `{0.2..0.6} µm × {2.5°..90°}` probes pass `OgcWorld::new` with 0 refused triangles; only `near-miss:0.4um-0.5deg` keeps its exact legacy mesh because `0.5° < 2.0°`).
    - Extended 55 OGC-refused probes (`37` snapped + `18` unsnapped): **`36 / 55` rescued** (**`36 / 37` snapped** rescued, only `0.4 µm @ 0.5°` keeps legacy; **`0 / 18` unsnapped** rescued across `Hole` corner, `Outer` reflex corner, and curved Bézier pairs where `PlanarArrangement` moves zero vertices and reproduces the sliver, keeping their exact legacy mesh).
- **DXF-AAMA Stage-1 detached exterior stub filter (`src/garment/dxf_aama/template.rs`, `docs/dxf-aama-astm.md`, `docs/meshing.md` — Review Low 1):**
  - Updated `sample_strictly_outside_material` with `segment_collinear_with_boundary` (matching `PlanarArrangement::build` Step 3 Case A: `< MIN_JUNCTION_ANGLE_DEG`, overlap `> 1e-9 m`, max perpendicular distance `<= EPS_SNAP_M`) so detached (`!any_on_boundary`) non-collinear `<= 10 µm` exterior stubs outside `outer` or inside a `hole` (e.g. `EXT_DETACHED_PAR_5UM`, tilted stubs, corner-outside stubs, hole stubs) drop in Stage 1 (`builds = 1`) with `"The internal line must stay inside the fabric"`, while detached `< 2.0°` collinear `<= 10 µm` lines (`EXT_DETACHED_ORTHO_5UM`, `EXT_DETACHED_3PT_5UM`, `EXT_DETACHED_3PT_8UM_2UM_8UM`, `EXT_DETACHED_IN_HOLE_5UM`) continue to project cleanly onto `outer`/`hole` (`kept = 1`, `builds = 1`, `prepare + compile` succeed).
- **Docstring / handoff wording fix (`tests/crossing_lines.rs`, `docs/handoff.md` — Review Low 2):**
  - Corrected the docstring of `double_back_320_row_sweep_matches_71da698_build_rule` and the `4041f9b` handoff entry below to state accurately that `expected_build` compares against `build_legacy_direct` (`triangulate_domain == build` on all `320/320` rows) while `validate_geometry` / `grading::apply::check` may return `Ok` where `build` / `triangulate_domain` fail during triangulation on the exact same `52` `2B_line_asym` rows as on `71da698`.
- **Branch-only test updates (`tests/crossing_lines.rs`, added on this branch; zero tests existing on `71da698` modified):**
  - `legacy_ogc_degenerate_face_routes_to_arrangement_and_arrangement_meshes_pass_ogc`: Part A before — asserted `1.2 µm` `poly.build` returned legacy under `boundaries_match_legacy`; after — asserts `1.2 µm` rescues via arrangement at panel level (`!junction_vertices.is_empty()`, 0 OGC-refused triangles, `VbdSolver::new` + `step` succeed) alongside `50 nm @ 90°`.
  - `legacy_ogc_refused_fallback_preserves_boundaries_and_non_ease_seams`: item 2 before — asserted standalone `p0.build(&mat)` returned legacy (`junction_vertices.is_empty()`); after — asserts garment `tmpl.compile()` with the `!allow_ease` seam restores legacy `uv` for `p0` via the garment-level retry (identical to `71da698`) while standalone `p0.build(&mat)` rescues via arrangement (`!junction_vertices.is_empty()`). All `52` golden fixtures in `historical_fixtures_mesh_bit_identically` (including `near-miss:0.4um-0.5deg`) remain bit-identical.
- **New regression tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 2 tests in `tests/crossing_lines.rs` (`22` total: `ogc_refused_panel_rule_and_garment_level_retry` covering unsewn/`allow_ease` rescue + `VbdSolver::new` + `step`, synthetic multi-near-miss panel with `>= 6` legacy OGC-refused triangles rescued to `0` and draped, `!allow_ease` garment-level retry, mixed both-kinds garment across all `6 × 2 = 12` panel/seam orders, both-fail legacy error, and `.json`/`.fcraft` save & reload; and `ogc_refused_probe_rescue_coverage` covering all `22` worker and `55` extended probes) and 1 test in `tests/dxf_aama.rs` (`32` total: `dxf_review_b5d_detached_exterior_stubs_drop_in_stage1_while_collinear_project`). All 3 new tests were verified failing on `4041f9b` first (`~/Developer/wt/logs-v029-f2/b5e-reproducers-before.log`) and passing after.
  - Passed (`fc-v029-b5e-checks.service`, logs in `~/Developer/wt/logs-v029-f2/b5e-final-*.log`): `cargo fmt --all -- --check` (exit 0); `cargo build --locked -j 10` (exit 0); `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit 0); `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit 0); all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit 0).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` (`~/Developer/wt/logs-v029-f2/b5e-final-test-cpu.log`): `218` suites, `1,418` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, default-feature desktop UI tests, or macOS/Windows native runs were executed.

## v0.2.9 crossing lines, Step 5 second correction (`t3/v029-crossing-lines`) — 16 December 2026

Second follow-up correction commit on `t3/v029-crossing-lines` on top of `ad5a5e6` (from `v029-base` `71da698`), implementing the owner fallback order, all blocking/medium/low findings from the independent review of `ad5a5e6`, and read-time stale fitting-cache handling for loose `.json` projects, without touching serialized formats or any test existing on `71da698`:

- **Owner fallback order & boundary-identity guard on `LegacyDisjointWithFallback` (`src/garment/meshing.rs`, `docs/meshing.md`):**
  - Split `has_degenerate_material_triangle` into `has_legacy_degenerate_triangle` (`area <= 1e-14 m²`) and `has_ogc_degenerate_triangle` (`ogc::initial_face_is_degenerate`), and added `boundaries_match_legacy` verifying every boundary key, endpoint, polyline shape, and arclength within `1e-12`.
  - `triangulate_validated` now follows the four-step owner order: (1) legacy compiles (`area > 1e-14 m²`) and passes OGC -> return legacy unchanged; (2) legacy compiles and OGC refuses it -> use the arrangement only if it succeeds **and** preserves every boundary curve and its length identically to legacy (keeping `!allow_ease` seams intact); (3) otherwise return the unmodified legacy mesh identically to `71da698` (restoring `near-miss:0.4um-0.5deg` to the 52-fixture golden set with 4-way entry parity); (4) only when legacy meshing itself fails (`Err` or `area <= 1e-14 m²`) does the arrangement (or its error) take over unconditionally (e.g. `50 nm @ 90°` compiles via arrangement and passes `VbdSolver::new` + `step`; `50 nm @ 0.5°` surfaces the `< 2.0°` error). `LegacyDisjoint` also enforces `has_legacy_degenerate_triangle` so `triangulate_domain` agrees with `PolygonPattern::build`.
  - Under the `boundaries_match_legacy` requirement, `0 / 22` OGC-refused `LegacyDisjointWithFallback` probe/fixture panels (`near-miss:0.4um-0.5deg`, `1.2 µm`, and 20 `0.2..0.8 µm × 2.5°..90°` probes) are rescued by arrangement because eliminating a sub-micrometre gap requires snapping a line vertex and shifting its boundary curve/length.
- **Double-back compatibility by construction (`src/garment/domain.rs`, `src/garment/planar_arrangement.rs`, `docs/meshing.md` — Review Medium 1):**
  - Restored `domain::is_double_back` to `71da698`'s exact predicate (`|(b - a) × (d - b)| < 1e-12 m² && (b - a) · (d - b) < 0`) for holes and internal lines, and added `domain::simple_outline` matching `71da698`'s `PolygonPattern::validate_for_build` outer check (`>= 3` finite points, edges `>= 1 µm`, no non-adjacent self-intersection at `1e-12 m`, no adjacent double-back rejection on `outer`), used by both `domain::validate_and_arrange_raw` and `PlanarArrangement::build`.
  - The 320-row double-back sweep (`2A_line_sym` 160 rows, `2B_line_asym` 100 rows, `2C_outer_v` 60 rows) compares `build` against `build_legacy_direct` with **0 differences**, `triangulate_domain == build` on all `320/320` rows, and `validate_geometry == grading::apply::check` against `71da698`'s pre-triangulation predicate (`validate_geometry`/`check` return `Ok` where `build`/`triangulate_domain` fail during triangulation on the same `52` `2B_line_asym` rows as on `71da698`); the `1.1 µm @ 48.45°` outer V-notch stays accepted standalone and with crossing internal lines.
- **DXF-AAMA corridor symmetry, line-projection distance, interior-snap guards, exterior stubs, and offset invariance (`src/garment/dxf_aama/template.rs`, `docs/dxf-aama-astm.md` — Review Blocking 1, Blocking 2, Medium 2, Low 1, Low 2):**
  - Replaced one-sided `samples.len() > 2 && is_diverging_polyline_chord` with symmetric, entity-order-independent `is_diverging_chord_pair` over `PolySource::{Outer, Hole, Line}` and `seg_local_idx`, measuring perpendicular distance to the target chord's supporting line within the target polyline's smooth-continuation projection span (`smooth_projection_span`), dropping longitudinal `20..64 µm` corridors (`ADV_B`, `ADV_B2`, `ADV_B_long`) while keeping diverging `>= 2.0°` 2-pt/multi-pt/curved pairs (`ADV_A1`, `ADV_A2`) in every DXF entity order and direction.
  - Added forward-direction guard `(points[0] - points[1]).dot(q - points[0]) > 0.0` on interior orthogonal projection (`ADV_C1_away_hook`) and `snapped_start_is_simple` (length, double-back, and non-adjacent self-intersection guard) on both forward ray extension and orthogonal projection (`ADV_C2_ray_self_cross`).
  - Dropped pure exterior `<= 10 µm` stubs ending on the outline/hole in Stage 1 (`sample_strictly_outside_material`, `builds = 1`), and evaluated `parallel_corridor_gap` in local coordinates relative to `a` with `CORRIDOR_BAND_TOL_M = 1e-11 m` so `10 µm` (`< 10 µm` kept, `>= 10 µm` corridor) and `100 µm` (`>= 100 µm` kept) thresholds are invariant to absolute coordinates.
- **Read-time stale fitting-cache handling for loose `.json` projects (`src/fitting.rs`, `src/agent_headless.rs`, `src/bin/cloth-fit.rs`, `src/bin/fashioncraft.rs`, `src/atelier.rs`, `src/atelier/documents_ui.rs`, `docs/fcraft.md`):**
  - Kept `FittingProject::compile()` strictly unchanged (`"Stale fitting cache: ..."`), and added `FittingProject::drop_stale_json_cache()` inside `FittingProject::load_with_warnings()` for loose `.json` files carrying `state: Some(_)`: compiles `self.template` (leaving `state` untouched with no new load error if the template fails to compile), checks finite values, vertex count, and `signature_matches(&self.template, &garment, stored, true)` (treating `mesh_signature: None` as mismatch), clears `state` and `mesh_signature` on mismatch, emits the exact `.fcraft` warning (`"The saved drape was dropped (<reason>); simulate again."`), and never writes to disk.
  - Updated all non-test `FittingProject::load` callers (`HeadlessSession::open`, `bin/cloth-fit.rs`, `bin/fashioncraft.rs`) to call `load_with_warnings`, report warnings to stderr, and surface them in `HeadlessSession.status` / `Atelier.status` (via `DocumentFiles::warnings` and `DocumentUi::converts_legacy`).
  - **Measured added open time on large projects with saved state (3 runs, CPU `test` profile, `~/Developer/wt/logs-v029-f2/b5d-measurements.log`):** `trench_12mm` (13 panels, `22,697` verts, `43,331` tris, `3,562.1 KB` `.json`): `+138.22..140.42 ms` (`load_with_warnings` `147.24..149.45 ms` vs `8.99..9.04 ms` parse-only; `0.29..0.35 ms` when `state = None`); `quilt_200line` (1 panel, 200 crossing lines, `10,404` verts, `20,402` tris, `1,541.2 KB` `.json`): `+167.40..168.02 ms` (`load_with_warnings` `171.39..172.02 ms` vs `3.99..4.00 ms` parse-only; `0.27..0.31 ms` when `state = None`).
- **Branch-only test updates (`tests/crossing_lines.rs`, added on this branch; zero tests existing on `71da698` modified):**
  - `historical_fixtures_mesh_bit_identically`: restored `near-miss:0.4um-0.5deg` to `EXPECTED` (`51 -> 52` fixtures with its exact `71da698` Linux x86-64 hashes).
  - `crossing_mesh_preserves_angle_and_area_bounds_away_from_acute_junctions`: restored `0.4 µm @ 0.5°` expectation to compile via unmodified legacy mesh (`build_legacy_direct` bit-identical, same OGC error).
  - `micro_v_notch_outline_builds_identically_and_real_double_backs_stay_rejected`: `triangulate_domain` on `macro_fold` outline now accepts `"Self-intersecting"` matching `validate_geometry`/`check`/`build`.
  - `legacy_ogc_degenerate_face_routes_to_arrangement_and_arrangement_meshes_pass_ogc`: Part A verifies `1.2 µm` returns legacy under boundary-identity preservation while `50 nm @ 90°` (legacy failure) compiles via arrangement and passes `VbdSolver::new` + `step`; Part B unchanged.
- **New regression tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 3 tests in `tests/crossing_lines.rs` (`20` total: `legacy_ogc_refused_fallback_preserves_boundaries_and_non_ease_seams`, `double_back_320_row_sweep_matches_71da698_build_rule`, `json_stale_fitting_cache_dropped_at_load_matching_fcraft`) and 2 in `tests/dxf_aama.rs` (`31` total: `dxf_review_b5c_corridor_symmetry_and_line_projection`, `dxf_review_b5c_interior_snap_guards_stubs_and_offset_invariance`). All 5 new tests were confirmed failing on `ad5a5e6` first (`~/Developer/wt/logs-v029-f2/b5d-reproducers-before.log`) and passing after.
  - **200-line timing (3 runs, CPU-only `test` profile, `~/Developer/wt/logs-v029-f2/b5d-timing.log`):** `602.05 ms` (`229.75 + 372.30 ms`), `616.72 ms` (`232.59 + 384.13 ms`), `618.33 ms` (`240.63 + 377.70 ms`), `builds = 2` (`builds = 16` unattributed).
  - Passed (`~/Developer/wt/logs-v029-f2/b5d-final-*.log`): `cargo fmt --all -- --check` (exit 0); `cargo build --locked -j 10` (exit 0); `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit 0); `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit 0); all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit 0).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` (`fc-v029-b5d-checks.service`, `~/Developer/wt/logs-v029-f2/b5d-final-test-cpu.log`): `218` suites, `1,415` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, default-feature desktop UI tests, or macOS/Windows native runs were executed.

## v0.2.9 crossing lines, Step 5 correction (`t3/v029-crossing-lines`) — 16 December 2026

Follow-up correction commit on `t3/v029-crossing-lines` on top of `307bad3` (from `v029-base` `71da698`), resolving all four blocking findings, both medium findings, and both low findings from the independent Step 5 review plus the edge-to-edge two-point tail clipping and OGC degenerate-initial-face fallback defects, without modifying Steps 3–4, serialized formats, `src/garment/planar_arrangement.rs`, or any test existing on `71da698`:

- **Tail clipping and multi-crossing rejection (`src/garment/dxf_aama/template.rs`, `docs/dxf-aama-astm.md` — Review B1, B2, Mac defect 1):**
  - Replaced `.last()` boundary picking in `clip_or_project_open_start` and `clip_closed_shape` with a unified `single_entry_crossing` helper over deduplicated sorted crossings against `outer` and all `holes` (also fixing the collinear perpendicular-distance denominator in `segment_ring_crossings`).
  - Partitions the segment by all boundary crossings and classifies each open sub-interval: clips at the unique **first** entry crossing nearest the outside endpoint only when every remaining sub-interval stays inside fabric (or, when no vertex of an open line sits in fabric — such as two-point edge-to-edge or hole-to-outer spans protruding within `FIT_BAND_M` at both ends — when there is a single contiguous in-fabric sub-interval followed by the far protruding tail, letting the reverse pass clip the far end cleanly). Segments that exit fabric and re-enter (concave U-bays, curved S-valleys, concave C-holes, or multi-point exterior jumps across bays/wings) are never truncated into fragments and are rejected with their out-of-fabric note.
- **Parallel-corridor filter & interior end-projection guards (`src/garment/dxf_aama/template.rs`, `docs/dxf-aama-astm.md` — Review B3, Medium 1):**
  - Removed the premature `overlap_u.max(overlap_v) > 5.0 * gap` short-circuit in `parallel_corridor_gap` so a segment pair counts as a corridor only when the overlapping stretch stays strictly inside `(10 µm, 100 µm)` at both overlap ends (`in_band(d_lo) && in_band(d_hi)`), and added `is_diverging_polyline_chord` so short chords of multi-segment `>= 2.0°` diverging crossings/T-junctions (e.g. `2.5°`, `5°`, `8°`, `10°`, `14.9°`) passing through the band are kept while `50 µm` corridors and `15 µm` duplicates stay dropped.
  - Guarded interior endpoint extension/projection in `clip_or_project_open_start` (`StrictlyInside`) so segments that already form a `10..100 µm` corridor with `outer`/holes, run nearly parallel (`< 2.0°`) to the target ring edge, or would create a corridor or sub-`2.0°` wedge are never projected onto the contour (ensuring 2-point and 3-point open `50 µm` corridors beside `outer` are dropped with `"too close (0.0500 mm)"`).
- **Verified error attribution & build-count hook reset (`src/garment/dxf_aama/template.rs` — Review B4, Low 2):**
  - Updated `isolate_internal_lines` so pairwise/multi-line quoted errors never commit dropping `.max()` blindly: it tentatively tries removing each quoted candidate (latest first so single-conflict 200-line pieces still resolve in `2` builds) and commits only when the remaining set builds cleanly; when multiple errors coexist, it tests each quoted candidate solo against `base_trial` to drop only solo-invalid lines and otherwise falls back to ordered divide-and-conquer `isolate_batch` (which now uses attribution only when a single quoted line belongs to `batch` and otherwise bisects, preserving earlier valid lines and innocent lines quoted via lexicographic provenance sorting).
  - Reset `LAST_CONVERT_MESH_BUILDS` to `0` at entry to `convert_with_rules` so early `Err` returns never leave a stale build count from an earlier call on the same thread.
- **Scale-invariant + absolute-clearance double-back check (`src/garment/domain.rs`, `docs/meshing.md` — Review Medium 2):**
  - Extracted `pub(crate) fn is_double_back(a, b, d)` (shared by `domain::simple` and `dxf_aama::template::is_double_back`), rejecting sharp turn-backs (`u_hat · v_hat < 0`) when either `|u_hat × v_hat| < 1e-6` (~`0.000057°`) or the perpendicular turn-back clearance `min(|u|, |v|) * |u_hat × v_hat| < 1e-9 m` (`1 nm`). Rejects the `2 µm`-leg `179.99999°` micro double-back (`0.35 pm` clearance) across all four entry points (`validate_geometry`, `grading::apply::check`, `triangulate_domain`, `build`) in full parity while keeping the `1.1 µm`-leg `48.45°` V-notch (`823 nm` clearance) accepted.
- **Shared OGC initial-face predicate on `LegacyDisjointWithFallback` and arrangement output (`src/ogc/world.rs`, `src/ogc/mod.rs`, `src/garment/meshing.rs`, `docs/meshing.md` — Mac defect 2):**
  - Factored OGC's exact initial-face check (`|(b - a) × (c - a)|² < 1e-24 m⁴`, i.e. area `< 5e-13 m²`) into `pub(crate) fn ogc::initial_face_is_degenerate(a, b, c)` used directly by both `OgcWorld::new` and `meshing::has_degenerate_material_triangle` (no copied constant, zero margin drift).
  - Any `LegacyDisjointWithFallback` legacy mesh that OGC would refuse now routes to the arrangement fallback instead of compiling an undrapable mesh, while every panel whose legacy mesh OGC accepts stays bit-identical (all 49 historical `71da698` golden fixtures plus `near-miss:8um-1.5deg` and `near-miss:8um-90deg` remain bit-identical). `triangulate_arrangement` also enforces `has_degenerate_material_triangle` on its output so arrangement meshes never emit OGC-degenerate faces.
- **Joint inter-line grading pin guard (`src/garment/grading/apply.rs`, `docs/meshing.md` — Review Low 1):**
  - Split `grade_internal_lines` into a mapping/tangent pass across all lines followed by a joint fixed-point unpinning pass checking each strictly disjoint (`1e-12 < d <= 10 µm`) pinned anchor against both boundary rays and incident rays of any other line anchor within `EPS_SNAP_M` (`10 µm`), unpinning conflicting near-outline anchors simultaneously so they grade via `field.map` as on `71da698` while preserving pinning for well-separated (`>= 2.0°` / `>= 1.0°`) and exact `0.0 m` anchors.
- **Branch-only test updates (`tests/crossing_lines.rs`, added on `f6e9eab`, not present on `71da698`):**
  - `historical_fixtures_mesh_bit_identically` and `crossing_mesh_preserves_angle_and_area_bounds_away_from_acute_junctions`: `near-miss:0.4um-0.5deg` (`0.4 µm @ 0.5°`) produces a legacy mesh that `OgcWorld::new` refuses (`"OGC degenerate initial face"`), so it now explicitly asserts OGC refusal on `build_legacy_direct` and routing to the arrangement fallback (which rejects `< 2.0°`), while all 49 historical fixtures plus `near-miss:8um-1.5deg` and `near-miss:8um-90deg` (51 OGC-valid fixtures) remain bit-identical to `71da698`. Zero tests existing on `71da698` were modified.
- **New regression tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 4 tests in `tests/dxf_aama.rs` (`29` total: `dxf_mac_defect1_edge_to_edge_two_point_tail_clipping_and_hole_rim`, `dxf_review_b1_b2_multi_crossing_rejection_and_double_end_clipping`, `dxf_review_b3_m1_corridor_filter_diverging_and_open_outline_corridors`, `dxf_review_b4_l2_error_attribution_keeps_innocent_lines_and_resets_build_hook`) and 3 tests in `tests/crossing_lines.rs` (`17` total: `micro_double_back_rejected_in_four_way_parity`, `grading_skips_pinning_when_two_near_outline_lines_would_form_acute_junction`, `legacy_ogc_degenerate_face_routes_to_arrangement_and_arrangement_meshes_pass_ogc`). All 7 new tests were verified failing on `307bad3` first (`~/Developer/wt/logs-v029-f2/b5c-reproducers-before.log`) and passing after.
  - **200-line timing (3 runs, CPU-only `test` profile, `~/Developer/wt/logs-v029-f2/b5c-timing.log`):** `644.80 ms` (`253.66 + 391.15 ms`), `630.05 ms` (`238.48 + 391.57 ms`), `641.99 ms` (`241.41 + 400.58 ms`), `builds=2` (`builds=16` on the companion unattributed concave-bay piece).
  - Passed (`~/Developer/wt/logs-v029-f2/b5c-final-*.log`): `cargo fmt --all -- --check` (exit 0); `cargo build --locked -j 10` (exit 0); `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit 0); `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit 0); all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit 0).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` (`fc-v029-b5c-checks.service`, `~/Developer/wt/logs-v029-f2/b5c-test-cpu.log`): `218` suites, `1,410` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, default-feature desktop UI tests, or macOS/Windows native runs were executed.

## v0.2.9 crossing lines, Step 5 (DXF-AAMA importer) + Step 2 review Low 1 & Low 2 (`t3/v029-crossing-lines`) — 15 December 2026

Implemented Step 5 (DXF-AAMA importer) plus Low 1 and Low 2 from the independent review of `f6e9eab` on `t3/v029-crossing-lines` (branched from `v029-base` `71da698`), without touching Steps 3–4, serialized formats, or `src/garment/planar_arrangement.rs`:

- **DXF-AAMA curved-outline tail clipping, near-touch projection, `EdgeGrid` parallel-corridor pre-filter, and single-build isolation (`src/garment/dxf_aama/template.rs`, `docs/dxf-aama-astm.md`):**
  - Replaced the `1 mm` / `10 %` inward pullback (`trim_polyline_start`/`trim_polyline_end`, `INTERNAL_INSET_M`, `INTERNAL_SHORT_M`) with multi-sample exterior tail clipping within `FIT_BAND_M = 0.30 mm` (or `INTERNAL_END_TOUCH_M = 0.15 mm` of raw `outline`) to the exact outer/hole boundary crossing point, plus forward ray extension (within `0.30 mm`, never reversing) or orthogonal projection onto outer/hole rims for interior ends within `0.15 mm`, and cyclic fit-band clipping for closed internal shapes. Lines straying farther outside remain rejected.
  - Replaced the blanket `MIN_LINE_CLEARANCE_M` (`0.1 mm`) scan with a deterministic sorted-bucket `EdgeGrid` parallel-corridor pre-filter (`MIN_PARALLEL_CORRIDOR_M = 0.1 mm`, rejecting non-intersecting elongated `< 15°` corridors in `10..100 µm` while allowing crossings, outline/hole T-junctions, and `<= 10 µm` near-misses).
  - Removed the per-line `domain::validate(&polygon, &outer)` loop call and the redundant `polygon.validate_geometry()?;` before `mesh_check.build(&material)`, running only cheap per-line checks (`samples()`, `domain::simple`, coarse out-of-material check, budgets) before a single `PolygonPattern::build` pass on the happy path. When `mesh_check.build` rejects internal lines, `isolate_internal_lines` applies arrangement error attribution (`O(1)` per attributed bad line) and divide-and-conquer binary isolation (`O(log N)` builds per unattributed bad line) instead of `O(N)` linear rebuilds. Added thread-local `#[doc(hidden)] pub fn last_convert_mesh_builds() -> usize` for deterministic build-count tests.
  - **200-line piece timing (synthetic `400 × 400 mm` `99 × 99` quilting grid + `15 µm` parallel duplicate + `0.5°` bad line, Omarchy Linux x86-64, CPU-only `test` profile):** `convert + prepare` dropped from `11,689.78 ms` (`5,790.55 ms` + `5,899.23 ms`) on `f6e9eab` to `603.02 ms` (`226.70 ms` + `376.31 ms`, **19.4× faster**), using `2` mesh builds (`16` builds on the companion 200-line unattributed concave-bay piece vs `201` linear).
- **Review Low 1 — scale-invariant `180°` double-back check (`src/garment/domain.rs`, `docs/meshing.md`):**
  - Replaced the unnormalized `(b - a).perp_dot(d - b).abs() < 1e-12` (`m²`) double-back test in `domain::simple` with a dimensionless unit-vector sine check (`u_hat.perp_dot(v_hat).abs() < 1e-9 && u_hat.dot(v_hat) < 0.0`). Outlines with `~1.1 µm`-leg acute V-notches accepted on `71da698` now pass all four entry points and mesh bit-identically to `71da698` via the legacy path, while genuine `180°` double-backs stay rejected at macro and micrometre scales.
- **Review Low 2 — acute-junction guard on grading `10 µm` pinning (`src/garment/grading/apply.rs`, `docs/meshing.md`):**
  - Preserved the spec §5.3 `EPS_SNAP_M = 10 µm` pinning rule while skipping boundary pinning for strictly disjoint base anchors (`1e-12 < d <= 10 µm`) whenever pinning would newly create a non-collinear junction below `2.0°` material / `1.0°` metric (`out.meshing_settings()`), letting those anchors grade via `field.map` as on `71da698` (exact `0.0 m` anchors and `>= 2.0°` / `>= 1.0°` anchors remain pinned).
- **Approved test updates (before / after):**
  - `tests/dxf_aama.rs` (`internal_line_ending_on_outline_is_shortened_and_prepares`, spec §7.1 `L891`): before — asserted `99.0`, `5.4`, `49.0` mm shortened lengths with `"shortened"` notes; after — asserts full `100.0`, `6.0`, `50.0` mm lengths, zero `"shortened"` notes, `last_convert_mesh_builds() == 1`, and `prepare` + `compile` succeed.
  - `tests/dxf_aama.rs` (`dxf_shallow_crossings_and_near_outline_crossings_import_and_prepare`, Step 2 test, sub-case `(c2)` only; `(a)`, `(b)`, `(c)`, `(d)` unchanged): before — asserted `kept_ids == ["line_1"]` and `"too close (0.0500 mm)"` note because `line_2` (`y = 0.10 mm` across `y = 1.05 mm`) pulled back `1 mm` to `y = 1.10 mm`; after — asserts `kept_ids == ["line_1", "line_2"]`, zero drop/shortening notes, `line_2` projected onto bottom edge (`y = 0.30 m`), and a single shared crossing vertex at `(0.10, 0.29895)` m (verified failing on both `71da698` and `f6e9eab`).
  - `tests/dxf_aama.rs` (`nearly_touching_internal_lines_are_filtered_in_convert_so_prepare_succeeds`, spec §7.1 `L1290`): before — dropped `Line 2` (`0.4 µm @ ~12°`) and `Line 3` (`50 nm` T-approach) with `"too close"` notes; after — keeps all three lines (`lines.len() == 3`, zero `"too close"` notes) and adds the companion unmeshable piece (`0.5°` crossing + `15 µm` parallel corridor dropped with `"0.50°"` / `"minimum 2.0°"` and `"too close"` / `"0.0150 mm"` notes, `prepare` + `compile` succeed).
  - `tests/dxf_aama.rs` (`dxf_importer_handles_internal_line_at_0_05mm_with_note_and_convert_invariant`, spec §7.1 `L1494`): before — asserted `"shortened"` note on `Line 1` (`0.05 mm` from top); after — asserts `Line 1` projects onto top edge (`0.0 mm` gap, `150.0 mm` length, no `"shortened"` note) while `Line 2` (`50 µm` parallel corridor) is still dropped with `"too close"` / `"0.0500 mm"` and `Line 3` stays kept (`non_imported_pattern_with_internal_line_at_0_05mm_still_compiles` untouched).
- **New tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 2 integration tests in `tests/dxf_aama.rs` (`25` total: `dxf_curved_outline_tail_clipping_projection_rejection_and_hole_rim_touch`, `dxf_200_line_piece_filters_corridor_and_isolates_bad_line_in_log_n_builds`) and 2 in `tests/crossing_lines.rs` (`14` total: `micro_v_notch_outline_builds_identically_and_real_double_backs_stay_rejected`, `grading_skips_pinning_near_outline_anchor_that_would_violate_angle_floor`). All 8 new/updated tests were verified failing on `f6e9eab` in a scratch detached worktree (even with build-count hook checks omitted) and passing after.
  - Passed (`fc-v029-b5-final.service`, logs in `~/Developer/wt/logs-v029-f2/b5-*.log`): `cargo fmt --all -- --check` (exit 0); `cargo build --locked -j 10` (exit 0); `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit 0); `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit 0); all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit 0).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` (`~/Developer/wt/logs-v029-f2/b5-test-cpu.log`): `218` suites, `1,403` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, default-feature desktop UI tests, or macOS/Windows native runs were executed.
- **Limitations:** Step 3 (`CompiledGarment::junction_vertices` OGC exclusion wiring and topological `extend_straight`) and Step 4 (zero-gap drafting helpers in `lines2d.rs` / `authoring/topology.rs` / `Command::CutAndExtend`) remain pending.

## v0.2.9 crossing lines, Step 2 correction: outline/hole corner exclusion, `LegacyDisjointWithFallback` compatibility, validation parity, DXF/grading fixes, and cross-platform golden checks (`t3/v029-crossing-lines`) — 15 December 2026

Follow-up correction commit on `t3/v029-crossing-lines` on top of `51b1542` (from `v029-base` `71da698`), addressing all blocking, medium, and low items from the independent Step 2 review plus the outline/hole narrow-corner exclusion and cross-platform golden test fix, without modifying `src/garment/dxf_aama/*`, serialized formats, or any test existing on `71da698` beyond the four already approved on `51b1542`:

- **Outline and hole corners excluded from the junction-angle floor (`src/garment/planar_arrangement.rs`, `docs/meshing.md`):**
  - Updated `PlanarArrangement::validate_junction_angles` so the `2.0°` material / `1.0°` metric floor applies only to adjacent incident edge pairs where at least one edge carries `SourceId::Line(_)` (open internal line or closed internal shape). Corners between two outline edges or between two edges of the same hole are existing material geometry and are never rejected by the floor; lines meeting an outline or hole edge below the floor remain rejected, and `pick_edge_pair_names` now prefers a pair containing an internal line when an edge carries shared provenance.
  - **Narrow-corner refinement protection:** Next to narrow outline slits (e.g. a `0.10°` placket slash) and narrow dart-like holes, `triangulate_arrangement` uses the exact same protection as `triangulate_domain_legacy` when holes or lines are present: the 2-metric-unit external bounding frame separating the convex hull from constraints, Spade 2.15.1's `RefinementParameters` native small-input-angle protection (Ruppert guard), and the 8-pass oversized-material-face centroid seeding loop. No vertex limit was raised.
- **`LegacyDisjointWithFallback` compatibility (`src/garment/domain.rs`, `src/garment/meshing.rs`, `docs/meshing.md`):**
  - Changed `ValidatedDomain::LegacyDisjointWithFallback` to store `{ outer_segment_names: Vec<String> }` (and boxed `ValidatedDomain::Arranged(Box<PlanarArrangement>)`) instead of eagerly running `PlanarArrangement::build(...)?` during validation. Panels that are legacy-disjoint (`eps = 1e-12 m`) with a `<= 10 µm` near-miss now pass validation identically to `71da698`, run unmodified `triangulate_domain_legacy` first, and lazily build/run the fallback arrangement (surfacing its error if that fails too) only if legacy triangulation returns `Err` or yields a degenerate `<= 1e-14 m²` triangle (which `PolygonPattern::build` already rejected on `71da698`).
  - Both review reproducers (`8 µm` at `1.5°`, `0.4 µm` at `0.5°`) and an `8 µm` at `90°` near-miss compile bit-identically to `71da698` and were added as golden fixtures (hashes recorded on `71da698` in `~/Developer/wt/v029-base-check`).
  - **Remaining differences across `validate_geometry` / `grading::apply::check` / `build` (only where they already differed on `71da698`):** `Material::validate()` is checked only in `build`; meshing-only failures (`max_vertices` exhaustion, CDT refinement failure, `Degenerate polygon triangle` `<= 1e-14 m²`, and now any fallback arrangement error triggered when legacy meshing fails or produces `<= 1e-14 m²` on a `LegacyDisjointWithFallback` panel) surface at `build` / `triangulate_domain` time; and `grading::apply::check` preserves `"the outline turns inside out"` as its first error message when `area <= 0`.
- **Validation parity (`src/garment/domain.rs`, `src/garment/meshing.rs`, `src/garment/grading/apply.rs`):**
  - `validate_and_arrange_raw` now validates `settings.validate()?`, `reserved_outer_names` (`name_ok` and uniqueness), and the outer contour (finite, `>= 3` points, no `< 1 µm` segment, `simple`, `area > 1e-8`) before returning any `ValidatedDomain` variant (while `domain::validate` retains `outer.is_empty()` compatibility for `tests/size_limits.rs::domain_validate_does_not_panic_on_empty_outer`).
  - `grading::apply::check` checks `area(&outer) <= 0.` first (keeping `"the outline turns inside out"`) and then delegates to `poly.validate_for_build().map(|_| ())`.
  - `meshing::triangulate_domain` now routes all inputs — including boundary-only (`holes.is_empty() && lines.is_empty()`) — through `validate_and_arrange_raw` -> `triangulate_validated`, giving identical accept/reject across `LegacyDisjoint` and `Arranged` variants while preserving unmodified Fast Path A (`exclude_outer_faces(true)`) on valid boundary-only inputs.
- **Medium & low review items (`src/garment/grading/apply.rs`, `src/garment/meshing.rs`, `src/garment/domain.rs`):**
  - Added `safe_unit_vec` (scale by `v.abs().max_element()` then `try_normalize`) in `src/garment/grading/apply.rs` for `line.tangents` alignment checks in `transform_on_outer_edge` and `AnchorPin::OuterCorner` (eliminating `DVec2(±inf, NaN)` underflow and mis-dispatch on subnormal-squared tangents such as `(-1e-200, 0.0)`).
  - Replaced both `.unwrap()` calls in `meshing.rs::assemble_atomic_chain` with `.ok_or_else(|| missing_err.to_string())?`.
  - Widened `grid.candidate_pairs(&contour_segs, 2e-12)` in `src/garment/domain.rs` (from `1e-12`) to eliminate 1-ULP bucket boundary loss near `1.0 m`.
- **Cross-platform golden / legacy cross-checks (`src/garment/polygon.rs`, `src/garment/meshing.rs`, `tests/crossing_lines.rs`):**
  - Made `meshing::triangulate_domain_legacy` `pub(crate)` and added `#[doc(hidden)]` helpers `PolygonPattern::domain_validation_kind` and `PolygonPattern::build_legacy_direct` (sharing private `assemble_meshed_polygon` with `PolygonPattern::build`).
  - Updated `tests/crossing_lines.rs::historical_fixtures_mesh_bit_identically` so on **every platform** (Linux, macOS, Windows) all 52 fixtures (49 historical + 3 `LegacyDisjointWithFallback` near-misses) assert the expected legacy path (`boundary_only` / `legacy_disjoint` or `legacy_disjoint_with_fallback`), zero `junction_vertices`, and bit-identical `uv`, `triangles`, `boundaries`, and `mesh_signature` against a direct `build_legacy_direct` call in the same run; the recorded `71da698` SHA-256 table is gated to `#[cfg(all(target_os = "linux", target_arch = "x86_64"))]` because platform `libm` 1-ULP differences alter 6 `garment_spec` meshes across OS/arch toolchains.
- **Branch test updates (before / after, both added on `51b1542`, neither existing on `71da698`):**
  - `tests/crossing_lines.rs` (`crossing_mesh_preserves_angle_and_area_bounds_away_from_acute_junctions`, `near_acute` `0.4 µm + 0.5°`): before — asserted `validate_geometry`, `apply::check`, and `build` all rejected `0.4 µm + 0.5°` up front; after — asserts `validate_geometry`, `apply::check`, and `build` all accept `0.4 µm + 0.5°` via the unmodified legacy path (`junction_vertices.is_empty()`), adds a `50 nm + 0.5°` sliver case asserting `validate_geometry` accepts while `build` and `triangulate_domain` trigger the fallback arrangement and reject `< 2.0°`, and adds a `50 nm + 90°` sliver case asserting fallback arrangement compiles cleanly with `1` junction vertex.
  - `tests/dxf_aama.rs` (`dxf_shallow_crossings_and_near_outline_crossings_import_and_prepare`): before — hedged sub-cases `(b)` and `(c)` with `if !any(line_2)` and only checked `dropped_count > 0` in `(d)`, so the test passed unmodified on `71da698`; after — `(a)` asserts the `"Internal line 2"` note mentions `"1.00°"` and `"minimum 2.0°"`, `(b)` and `(c)` assert `kept_ids == ["line_1", "line_2"]`, no `"Internal line 2"` note, and a single shared crossing vertex in the compiled garment, adds `(c2)` (vertical arm starting at `y = 0.10 mm <= 0.15 mm` across `y = 1.05 mm`, pulled back to `y = 1.10 mm` and dropped with `"too close (0.0500 mm)"`, `prepare` succeeds), and `(d)` asserts `lines.len() >= 2` kept plus `"Delaunay refinement"` / `"vertex budget"` in every drop note. Verified failing on `71da698` in `~/Developer/wt/v029-base-check` before removing the temporary test copy.
- **New tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added `garment::planar_arrangement::tests::outline_and_hole_narrow_corners_are_excluded_from_junction_angle_floor` (33 unit tests in `planar_arrangement`) and 3 integration tests in `tests/crossing_lines.rs` (`12` total): `narrow_outline_slit_and_dart_hole_corners_are_not_junctions`, `validation_parity_across_all_four_entry_points`, and `grading_subnormal_squared_tangent_normalizes_without_nan_or_misdispatch`. All 5 new/updated `tests/crossing_lines.rs` tests were verified failing on `51b1542` and passing after the fix.
  - Passed (`fc-v029-b2c-final-*.service`, logs in `~/Developer/wt/logs-v029-f2/b2c-final-*.log`): `cargo fmt --all -- --check` (exit 0); `cargo build --locked -j 10` (exit 0); `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit 0); `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit 0); all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit 0).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` (`~/Developer/wt/logs-v029-f2/b2c-final-full-cpu-test.log`): `218` suites, `1399` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, or macOS/Windows native runs were executed.

## v0.2.9 crossing lines, Step 2: mesher integration, validation parity, and curved-outline grading (`t3/v029-crossing-lines`) — 15 December 2026

Implemented Step 2 on `t3/v029-crossing-lines` on top of `c1940ba` (from `v029-base` `71da698`), wiring `src/garment/planar_arrangement.rs` into domain validation, constrained Delaunay meshing, and curved-outline grading without modifying serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` format 1), `src/garment/template.rs`, `src/garment/dxf_aama/*`, or any multi-layer-seams/board/drafting files:

- **Validation parity & exact legacy fast path (`src/garment/domain.rs`, `src/garment/polygon.rs`, `src/garment/meshing.rs`):**
  - Added crate-internal `ValidatedDomain::{LegacyDisjoint, LegacyDisjointWithFallback(PlanarArrangement), Arranged(PlanarArrangement)}` and `domain::validate_and_arrange_raw(outer, reserved_outer_names, outer_segment_names, holes, lines, settings)` using sorted-bucket `EdgeGrid` pruning (`O(S log S)`).
  - `domain::validate`, `PolygonPattern::validate_for_build` / `validate_geometry`, `grading::apply::check`, `PolygonPattern::build`, and `meshing::triangulate_domain` all route through `validate_and_arrange_raw`, so all entry points accept/reject the exact same panels (including pre-validating the fallback arrangement on `LegacyDisjointWithFallback`).
  - `ValidatedOutline` caches `ValidatedDomain` from `validate_for_build` into `PolygonPattern::build` -> crate-internal `meshing::triangulate_validated`, eliminating double arrangement builds. `reserved_outer_names` (`&poly.edges`) preserves duplicate-name rejection against outer edges, while per-chord semantic `outer_segment_names` ensure synthetic `"@part_i_j"` labels never leak into error messages or outputs.
  - Every panel satisfying the exact legacy disjointness predicate (`eps = 1e-12 m`) executes the unmodified legacy triangulation path bit-identically; `LegacyDisjointWithFallback` tries legacy triangulation first and falls back to the pre-validated arrangement only if legacy triangulation returns `Err` or produces a degenerate material triangle (`area <= 1e-14 m²`).
- **Arrangement mesher integration & `junction_vertices` (`src/garment/meshing.rs`, `src/garment/polygon.rs`, `docs/meshing.md`):**
  - Implemented `triangulate_arrangement` with early `max_vertices` checking, defensive `!cdt.can_add_constraint` error checks (never panicking), `EdgeGrid`-accelerated post-arrangement `seed_grid_arrangement` for quad mode, exact post-arrangement cycle winding classification (`outer_cycle`, `hole_cycles`), topological boundary chain recovery via Spade constrained-edge walks, and exact preservation of arrangement vertex coordinates in `uv`.
  - Kept `pub fn refine_longest_edge` signature unchanged while adding private `refine_longest_edge_with_splits` to record Rivara edge splits and expand atomic chains when `!settings.refine.is_empty()`.
  - Exported `junction_vertices: BTreeSet<usize>` (interior crossings and T-junctions involving an internal line only; empty on legacy Fast Path A/B panels) on `TriangulatedContour` and `MeshedPolygon`. (`CompiledGarment::junction_vertices` belongs to the multi-layer-seams track and is intentionally not added here; it will be wired in Step 3 after rebasing.)
- **Curved-outline grading (`src/garment/grading/apply.rs`, `docs/grading.md`):**
  - Updated `grade_polygon` to map internal-line anchors with outer-corner pinning first (`out.points[i]`), then normalized arclength-fraction pinning onto flattened graded outer edges (`0.0 m` bow) and graded hole rims, falling back to `field.map` in the interior.
  - Added consistent `line.tangents` transformation: corner edge disambiguation (shared curve midpoint, alignment, or one-sided inward Jacobian), independent `tau_base` / `tau_graded` boundary derivative frames with near-zero derivative fallback and de Casteljau `sub_arc_ratio` scaling on curved boundaries, and local 2×2 `Field` Jacobian `J_field(p) * t_k` for strictly interior curved lines/shapes. **Declared behaviour change:** existing strictly interior curved internal lines/shapes (`tangents != DVec2::ZERO`) now transform `line.tangents` with the grading field; strictly interior straight lines (`tangents == DVec2::ZERO`) remain bit-identical.
- **Approved existing test expectation updates (before / after):**
  - `tests/shapes2d.rs:173` (`internal_shapes_replicate_centre_to_centre`): before — overlapping `Command::InternalShape` copies (`size: 0.1, interval_m: 0.05`) asserted `.is_err()`; after — asserts `Ok` compiling with 2 closed overlapping shapes.
  - `tests/shapes2d.rs:484` (`internal_polygon_creates_closed_shape_validates_and_undoes`): before — `Command::InternalPolygon` touching `x = 0` was inside the rejected `bad` list asserting `.is_err()`; after — asserts `Ok` compiling with 1 closed shape, while bowtie and outside-panel cases stay `Err` with zero mutation.
  - `tests/drafting_tools.rs:447` (`crossing_outside_and_duplicate_lines_fail_without_mutation`): before — Case 2 `(0.3, 0.1) -> (0.3, 0.5)` crossing asserted `.is_err()`; after — Case 2 asserts `Ok` compiling with 2 lines, Case 1 (outside panel) and Case 3 (zero-length) stay `Err` without mutation, and a self-intersecting bowtie case was added staying `Err` without mutation.
  - `tests/dxf_aama.rs:974` (`crossing_internal_lines_drop_the_crossing_one_with_note_and_prepare`, moved from Step 5 to Step 2 by approved addendum without editing `src/garment/dxf_aama/*`): before — dropped both Line 2 (90° crossing) and Line 3 (self-intersecting bowtie), asserting `lines.len() == 1` and notes for both `"Internal line 2"` and `"Internal line 3"`; after — asserts `line_1` and `line_2` are kept by name, no `"Internal line 2"` note remains, `"Internal line 3"` bowtie is still dropped with its note, and the prepared garment compiles with a single shared crossing vertex at `(0.10, 0.15)` m belonging to both line chains. Added `dxf_shallow_crossings_and_near_outline_crossings_import_and_prepare` covering crossings below (`1.0°`) and above (`2.5°`) the `2.0°` floor, a crossing next to the outline (`0.30 mm`), and a mesher-budget-exhausting crossing corridor proving `convert` isolates/drops rejected lines with notes and `prepare` never fails.
- **New tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added `tests/crossing_lines.rs` (`9 passed; 0 failed; 0 ignored`, 1.39 s): `historical_fixtures_mesh_bit_identically` (49 golden fixtures recorded directly from base `71da698` in `~/Developer/wt/v029-base-check`: 6 `examples/templates/*.json`, 7 valid `tests/fixtures/rewrite/*.json`, 2 basic presets, and 34 `garment_spec` presets covering all 31 `bench.json` specs plus `polo`, `trench`, `blazer`, asserting bit-identical `mesh.uv`, triangles, boundaries, and `mesh_signature`), `crossing_lines_produce_valid_manifold_mesh_with_exact_intersections`, `crossing_mesh_preserves_angle_and_area_bounds_away_from_acute_junctions`, `crossing_lines_and_closed_shapes_preserve_total_area_and_mass` (triangles, quads, and Rivara `RefineZone`), `quilting_lattice_n_by_m_crossings_meshes_and_preserves_every_chain` (`10×10` orthogonal and `12×12` diagonal), `collinear_overlapping_lines_and_sub_tolerance_near_misses_mesh_cleanly`, `holes_reject_overlap_shared_edge_and_pinch_while_closed_shapes_share_edges`, `graded_curved_panel_keeps_zero_gap_endpoints_and_tangents_on_outline`, and `performance_200_crossing_lines_quilting_grid` (`10,404` vertices, `20,402` triangles, `10,400` junctions in `0.184 s`).
  - Passed (`~/Developer/wt/logs-v029-f2/b2-final-*.log`, `b2-templates.log`): `cargo fmt --all -- --check` (exit 0); `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit 0); `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit 0); `cargo build --locked -j 10` (exit 0); all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit 0).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` (`fc-v029-b2-checks2.service`, `~/Developer/wt/logs-v029-f2/b2-full-cpu-test.log`): `218` suites, `1395` passed, `1` failed, `6` ignored (note: `tests/crossing_lines.rs` had one clippy-only `Material { density: 0.25, ..Default::default() }` refactor afterward and was re-verified `9/9` passed). The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, or default-feature desktop UI tests were run.
- **Limitations:** `CompiledGarment::junction_vertices` OGC exclusion wiring and topological `extend_straight` (Step 3), zero-gap drafting helpers in `lines2d.rs` / `authoring/topology.rs` / `Command::CutAndExtend` (Step 4), and DXF-AAMA curved-outline clipping/parallel-corridor pre-filter updates (Step 5) remain for subsequent steps.

## v0.2.9 crossing lines, Step 1 Round 3: tolerance consistency fixes in `planar_arrangement.rs` (`t3/v029-crossing-lines`) — 15 December 2026

Follow-up commit on `t3/v029-crossing-lines` on top of `bcf41c2` (from `v029-base` `71da698`) fixing Blocking 1, Blocking 2, Medium 3, and both Low items from the second independent Step 1 review, touching only `src/garment/planar_arrangement.rs`, `docs/handoff.md`, and `docs/meshing.md`, with zero logic/assertion edits to any of the 26 existing tests (only updating the stale comment noted in Low 1):

- **Explicit `<= EXACT_COINCIDENCE_M` vertex-on-segment touch handling & verifier parity (Blocking 1):** Added Phase 3B in `run_step3_intersections_and_collinear` to explicitly handle physical `<= EXACT_COINCIDENCE_M` (`1e-12 m`) vertex-on-segment touches skipped by Step 2 and missed by `canonical_segment_intersection`'s dimensionless parameter gate `|u| <= 1e-12`. Movable un-snapped `Line` endpoints with `0 < perp <= 1e-12 m` project onto the target segment (`snapped = true`) and split it without bending `Outer`/`Hole`; exact `perp == 0.0` touches split without moving the vertex or marking `snapped = true`; immovable vertices (`Outer` reflex corners, `Hole` corners, interior curve samples) touching a `Line` segment interior split the `Line` edge without moving; `Hole`-to-`Outer`/`Hole` touches within `1e-12 m` are rejected immediately (`"Holes must not touch or cross another outline"`). Updated `verify_zero_crossings` to reject any unsplit physical `<= EXACT_COINCIDENCE_M` endpoint-on-segment touch between non-adjacent edges.
- **Consistent `EXACT_COINCIDENCE_M` (`1e-12 m`) collinear tolerances (Blocking 2):** Replaced the four `1e-9 m` collinear thresholds (`both_immovable_exact`, Case A `else if perp <= 1e-9`, Case A `h_tol`, and `verify_zero_crossings` `perp_c`/`perp_d <= 1e-9`) and `canonical_segment_intersection`'s point-agreement guard with `EXACT_COINCIDENCE_M` (`1e-12 m`), while keeping `EPS_MERGE_M` (`0.1 µm`), `EPS_SNAP_M` (`10 µm`), and `MIN_COLLINEAR_OVERLAP_M` (`1e-9 m`) semantics per spec. Allowed movable un-snapped authored `Line` endpoints of `e_hi` in Case A (`h_end`) to project onto `e_lo` within `EPS_SNAP_M` (preserving `mutual_equal_priority_near_miss_does_not_oscillate`) while keeping immovable curve samples at `EXACT_COINCIDENCE_M` so disjoint curved lines and parallel holes `0.5 nm` apart stay untouched with zero junctions and no false non-convergence.
- **Step 2 merged `cluster_sources` & updated-vertex simplicity re-check (Medium 3):** Maintained mutable `cluster_sources` in `run_step2_t_junction_snap` so merging one endpoint of an open polyline into an earlier-source split vertex prevents another endpoint of the same polyline from also merging into it and forming a pinch loop, and re-checked `move_preserves_polyline_simplicity` against updated `vertices` as each snap commits.
- **Low items:** Updated the stale draft-geometry comment in `five_degree_wedge_dist_bc_under_10um_straight_curved_and_pass1_snap` (no code or assertion change) and removed the unused `line_closed: Vec<bool>` local variable in `PlanarArrangement::build`.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 6 regression tests (32 total in `garment::planar_arrangement::tests`, all 26 existing tests unchanged in code/assertions), all 6 confirmed failing on `bcf41c2` under `timeout 60` (`~/Developer/wt/logs-v029-f2/r3-reproducers-before.log`) and passing after the fix (`32 passed; 0 failed; 0 ignored`, 0.13 s, `~/Developer/wt/logs-v029-f2/r3-reproducers-after.log`): endpoint-on-segment `5e-13 m` on `Line` and `Outer` (plus `dist == 0.0` `!snapped` and direct `verify_zero_crossings` rejection), immovable `Outer` reflex corner / `Hole` corner / interior curve sample `5e-13 m` from a `Line` interior (plus `Hole`-to-`Outer` rejection), `0.5 nm` aligned and `1 mm`-staggered disjoint curved lines, two `Hole`s with parallel edges `0.5 nm` apart (and `5e-13 m` rejection contrast), and Step 2 co-located split dedup on an open U-shape `50 nm` apart across an earlier-source split.
  - Passed (`fc-v029-b1r3-checks.service`, logs in `~/Developer/wt/logs-v029-f2/r3-*.log`): `cargo fmt --all -- --check`; `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings`; `cargo clippy --locked --all-targets -j 10 -- -D warnings`; `cargo build --locked -j 10`; all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4`: `217` suites, `1385` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) in `~/Developer/wt/v029-base-check` bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads, GPU tests, or default-feature desktop UI tests were run.
- **Limitations:** Same as Step 1 — `planar_arrangement.rs` remains standalone and is not yet wired into `domain::validate`, `meshing::triangulate_domain`, `polygon.rs`, `template.rs`, `grading`, drafting tools, or importers (Steps 2–5).

## v0.2.9 crossing lines, Step 1 Round 2: review fixes in `planar_arrangement.rs` (`t3/v029-crossing-lines`) — 15 December 2026

Follow-up commit on `t3/v029-crossing-lines` on top of `19148a3` (from `v029-base` `71da698`) fixing all blocking items 1–4, medium item 5, and the three low items from the independent Step 1 review, with zero changes outside `src/garment/planar_arrangement.rs`, `docs/handoff.md`, and `docs/meshing.md`, and zero modifications to any of the 17 existing tests:

- **Termination & acyclic remapping (Blocking 1):** Added hop-bounded `resolve_remap_root` (`<= remap.len()`) and made `apply_vertex_remap` cycle-safe (`Result<(), String>`). In Step 3 Case A (`run_step3_intersections_and_collinear`), remap targets and split vertices are frozen for the rest of the pass, pairs whose higher-priority endpoints already moved are deferred to the next pass, and every remap resolves its target root and updates merged `cluster_sources` — making `vertex_remap` strictly acyclic by construction. Also bounded the union-find `find` loop in Step 1 (`<= parent.len()`).
- **Exact curved-contour sharing and curve-sample coincidences (Blocking 2):** Restricted pre-pass `resolve_exact_immovable_coincidences` strictly to `<= EXACT_COINCIDENCE_M` (`1e-12 m`) and extended it to deduplicate immovable `Line` vertices (interior curve samples) onto coincident `Outer`/`Hole` vertices without ever moving contours or snapping disjoint `Line` curve samples Line-to-Line. Allowed `perp == 0.0` in Step 3 Case A (with closer-endpoint tie-break, Low 1) and restricted Step 3 Case A `h_end`-on-`e_lo` splitting for `Line`-to-`Line` pairs to `<= 1e-9 m` so disjoint curved lines `80 nm` apart never splice into each other.
- **Step 3 Case B crossing binding cap (Blocking 3):** Restricted existing-vertex crossing binding in `run_step3_intersections_and_collinear` to `EPS_MERGE_M` (`0.1 µm`) and excluded vertices moved in Case A during the same pass, preventing crossings from binding to earlier-pass derived crossings, curved-leg interior samples, or nearby reflex `Outer` corners beyond `0.1 µm`.
- **Step 2 unconnected near-miss guards (Blocking 4):** Enforced `dist > EXACT_COINCIDENCE_M` in `run_step2_t_junction_snap` while recording `already_exact_on_edge` so an exact T-junction (`dist <= 1e-12 m`) is neither marked `snapped` nor yanked off its segment onto a farther segment. Rejected candidates when any neighbour of `v` already lies on the same input segment `(source, segment_idx)`, was already snapped to that edge in the same pass, or lies within `EPS_SNAP_M` at least as close to the edge as `v` (preserving `5°` wedges across mid-segment T-junctions).
- **Overflow-safe spatial grids & low items (Medium 5, Low 1–3):** Added `i128`/`u128` `cell_span_exceeds` and `CELL_COORD_LIMIT` guards with deterministic fallback scans in `VertexGrid::query_radius`, `EdgeGrid::new`, and `EdgeGrid::query_aabb` (eliminating `i64` span overflow and unbounded loops on huge coordinate spans or radii). Added closer-endpoint ordering in Case A, immediate break on non-converging no-op passes, and `&self` on `validate_regions_and_manifold`.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `CARGO_TARGET_DIR=~/Developer/wt/target-v029-f2`, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 9 regression tests (26 total in `garment::planar_arrangement::tests`, 17 existing tests untouched), all 9 confirmed failing or hanging under `timeout 15` on `19148a3` before the fix and passing after (`26 passed; 0 failed; 0 ignored`, 0.13 s): 4-line remap-cycle termination + synthetic cycle guard, exact `0.0 m` curved outer sharing via `shapes2d::outline_to_shape`, curve sample coincident with an `Outer` vertex (`0.0 m` and `5e-13 m`), disjoint curved lines `80 nm` apart (zero movement, zero junctions), `5°` wedge with `dist(B, C) <= 10 µm` (`B` at `80 µm`) across straight legs and a Pass-1 snap, `5°` wedge with a curved leg sample `< 9 µm` from `C`, mid-segment T-junction `5°` wedge and `dist == 0.0` not-snapped check, crossing `8.49 µm` from a reflex `Outer` corner passing the angle floor, and `EdgeGrid`/`VertexGrid` huge-span safety.
  - Passed: `cargo fmt --all -- --check`; `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings`; `cargo clippy --locked --all-targets -j 10 -- -D warnings`; `cargo build --locked -j 10`; all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`).
  - Full CPU suite `cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4`: `217` suites, `1379` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), matching `v029-base` (`71da698`) bit-for-bit (`~/Developer/wt/logs-v029-f2/base-trench-check.log`). No GPU workloads or GPU tests were run; default-feature desktop UI tests were not run.
- **Limitations:** Same as Step 1 — `planar_arrangement.rs` remains standalone and is not yet wired into `domain::validate`, `meshing::triangulate_domain`, `polygon.rs`, `template.rs`, `grading`, drafting tools, or importers (Steps 2–5).

## v0.2.9 crossing lines, Step 1: standalone deterministic planar arrangement (`t3/v029-crossing-lines`) — 15 December 2026

Implemented Step 1 on `t3/v029-crossing-lines` from `v029-base` (`71da698`) as a standalone CPU-only module with zero changes to existing callers, physics, serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` format 1), or existing test files:

- **Module naming resolution (`src/garment/planar_arrangement.rs`, `src/garment/mod.rs`):** `src/garment/arrangement.rs` already exists on `v029-base` as the 3D avatar-landmark panel-arrangement module used across `agent_headless`, `atelier`, `fitting`, `garment_spec`, and `tests/arrangement.rs`. The new 2D material-space PSLG arrangement therefore lives in standalone `src/garment/planar_arrangement.rs` (`pub mod planar_arrangement;` in `src/garment/mod.rs`), leaving `src/garment/arrangement.rs` and all existing callers untouched.
- **Deterministic PSLG arrangement (`src/garment/planar_arrangement.rs`, `docs/meshing.md`):**
  - Sorted-bucket `VertexGrid` and `EdgeGrid` backed by `BTreeMap` (zero `HashMap` / `HashSet` iteration), feature-kind priority (`Outer` 3 > `Hole` 2 > `Line` 1), immutable `Outer` and `Hole` vertices (never moved or merged with each other), and permutation-/reversal-invariant canonical intersection points.
  - Unconnected-near-miss snapping (`EPS_SNAP_M = 1e-5` m = 10 µm) restricted to un-snapped authored `Line` anchors with one canonical target per vertex by total order `(dist, Reverse(priority), source_order, segment_idx)` and equal-priority mutual-oscillation tie-break; once snapped, vertices remain permanently anchored (`snapped = true`). Interior curve samples and derived crossing vertices never snap in Steps 1–2 or `Line`-to-`Line`; an interior curve sample may project at most once in Step 3 onto a nearly collinear higher-priority `Outer` or `Hole` supporting segment within `EPS_SNAP_M`.
  - Exact intersection splitting with `EPS_MERGE_M = 1e-7` m (0.1 µm) clustering, bounded `<= 8`-pass convergence (`MAX_ARRANGE_ITERS = 8`) with an explicit non-convergence error and independent sorted-`EdgeGrid` post-pass zero-crossing verification, and early `max_vertices` guard.
  - Junction-angle floor rejecting non-collinear meetings below `2.0°` in material space or `1.0°` in metric space with an explicit error naming both semantic boundary/line IDs and the measured angle.
  - Unrefined-CDT region and manifoldness validation on post-arrangement cycles (`outer_cycle`, `hole_cycles`) using exact integer winding numbers: rejects overlapping/nested/exterior/edge-sharing/pinch holes and internal lines leaving fabric or crossing hole interiors, while allowing crossing/touching lines and edge-sharing/touching/overlapping closed internal shapes.
  - Exports `junction_vertices: BTreeSet<usize>` containing exclusively interior crossings and T-junctions involving an internal line (omitting ordinary outer-contour corners).
- **Unit tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `RAYON_NUM_THREADS=2`, `--test-threads=4`):**
  - Added 17 unit tests inside `src/garment/planar_arrangement.rs` covering X/triple crossings, outline and hole-rim T-junctions, the `5°` three-line acute wedge (no collapse), `15°` curved crossing (no curve zipping), one-time collinear curve-sample projection onto `Outer` (and zero `Line`-to-`Line` snapping), unconnected near-miss snapping and multi-pass snap-bend convergence, mutual equal-priority tie-break, determinism across repeated runs and permuted/reversed line orderings, `2.0°` material / `1.0°` metric angle rejections (naming semantic IDs), the hole rejection matrix vs allowed edge-sharing closed shapes, concave-bay exterior line rejection, early vertex-budget and zero-crossing verifier guards, and `10×10` / `100×100` (`10,000`-crossing) quilting lattices.
  - Passed: `cargo fmt --all -- --check`; `cargo clippy --locked --no-default-features --all-targets -j 6 -- -D warnings`; `cargo clippy --locked --all-targets -j 6 -- -D warnings`; `cargo build --locked -j 6`; all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`); `cargo test --locked --no-default-features --lib -j 6 planar_arrangement -- --test-threads=4` (`17 passed, 0 failed, 0 ignored`, 0.14 s).
  - Full CPU suite `cargo test --locked --no-default-features -j 8 --no-fail-fast -- --test-threads=4`: `217` suites, `1370` passed, `1` failed, `6` ignored. The sole failure is `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (`collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm`), verified bit-for-bit identical on `v029-base` (`71da698`) in `~/Developer/wt/v029-base-check`. No GPU workloads or GPU tests were run; default-feature desktop UI tests were not run.
- **Limitations:** Step 1 is standalone and not yet wired into `domain::validate`, `meshing::triangulate_domain`, `polygon.rs`, `template.rs`, `grading`, drafting tools, or importers (planned for Steps 2–5).

## v0.2.9 front 1: garment size limits, total budgets, and hole `segment_length` (`t3/v029-size-limits`) — 14 December 2026

Implemented on `t3/v029-size-limits` from `main` (`6742fd2`) to support large garments (hundreds of panels, about a thousand seams, and quilted pieces with more than 64 internal lines) without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1) or cloth physics:

- **Lifted template, domain, importer, authoring, pin, and audit caps (`src/garment/template.rs`, `src/garment/domain.rs`, `src/garment/pins.rs`, `src/authoring.rs`, `src/atelier/pins_ui.rs`, `src/garment/spec_json_import.rs`, `src/garment/svg_import.rs`, `src/garment/dxf_aama/read.rs`, `src/garment/dxf_aama/template.rs`, `src/pattern_import.rs`, `src/garment/seam/audit.rs`):**
  - Exported shared constants `MAX_PANELS = 1024` (was 128; matches `dxf_aama::read`'s 1024-piece limit) and `MAX_SEAMS = 4096` (was 512) from `garment::template` and wired them across `spec_json_import`, `svg_import`, `dxf_aama::{read,template}`, `pattern_import`, `seam::audit`, `pins::resolve_frozen`, and bulk pin/freeze/deactivate/solidify group transactions in `authoring.rs` and `atelier/pins_ui.rs` (keeping `MAX_PIN_TARGETS = 65_536`).
  - Lifted per-panel limits in `garment::domain` to `MAX_HOLES_PER_PANEL = 256` (was 32), `MAX_INTERNAL_LINES_PER_PANEL = 512` (was 64), `MAX_INTERNAL_LINE_POINTS = 512` (was 64), and `MAX_PANEL_SAMPLES = 32_768` (was 8,192), keeping `MAX_LINE_SAMPLES = 4096`. Kept `domain::validate` non-panicking on empty `outer` slices (`segments()` guards `closed && !points.is_empty()`), matching `main`.
  - Audited and kept `CutInfo::fold_edge` byte length (`128`, vs 80-byte boundary name cap), per-seam-side chain length (`1..=128` segments), `RepeatTrim` copies (`1..=128`), legacy rectangular `Pattern` grid cells (`1..=128`), `graphics`/`trims` (`4096`), and `seam_tears` (`64`). Verified no bitmasks, fixed arrays, or narrow (`u8`/`u16`) index casts depend on the old caps (`ogc/canonical.rs` and `vbd/coloring.rs` already fall back cleanly to unrestricted paths).
- **Garment-wide hostile-file budgets (`src/garment/template.rs`, `src/garment/seam/audit.rs`, `docs/meshing.md`, `docs/template-format.md`, `docs/drafting-tools.md`):**
  - Added `MAX_TOTAL_SEAM_SEGMENTS = 16_384` (enforced identically in both `GarmentTemplate::compile()` and `seam::audit::report()`), `MAX_TOTAL_SAMPLE_POINTS = 250_000`, `MAX_TOTAL_VERTICES = 2_000_000`, and `MAX_TOTAL_TRIANGLES = 4_000_000`.
  - **Budget sizing & compatibility:** `main` had no garment-wide totals (only per-panel limits of `<= 100,000` vertices, `<= 4,096` outline samples, `<= 8,192` combined samples, `<= 128` panels, and `<= 512` seams with `1..=128` segments per side). The new budgets (`2,000,000` vertices, `4,000,000` triangles, `250,000` sample points, `16,384` seam segments) accept every realistic garment — e.g. up to 20 panels at `main`'s 100,000-vertex per-panel maximum, up to 120 max-resolution legacy `128×128` rectangles (`1,996,920` vertices / `3,932,160` triangles), and garments of several hundred panels at ordinary densities — while deliberately rejecting pathological inputs that `main` previously accepted: `21..=128` polygon panels summing to `> 2,000,000` vertices (or `> 4,000,000` triangles), `121..=128` legacy `128×128` rectangles, `> 250,000` total sample points (e.g. `62+` panels with `4,096`-sample outlines), and `> 16,384` total seam segments (`65+` long chain seams). This rejection is an intentional hostile-file protection.
  - `GarmentTemplate::check_garment_budget()` runs before meshing with bounded per-edge outer-contour flattening (stopping immediately above 4,096 samples per panel or `MAX_TOTAL_SAMPLE_POINTS`, checking per-panel hole/line caps before allocating `line_paths`, and propagating invalid internal-line errors rather than skipping them) and computes a conservative lower bound on vertices and triangles from each panel's net material area, metric constraint spacing, and `target_edge_m`/`anisotropy`/`quads` density (rejecting hostile high-density files immediately before CDT runs); `compile()` delegates to crate-internal `compile_with_mesh_budget(MAX_TOTAL_VERTICES, MAX_TOTAL_TRIANGLES)`, which also enforces exact cumulative vertex/triangle counts after each panel meshes (e.g. catching `RefineZone` expansion). Single-panel pre-mesh overflow errors stop immediately and name only that panel; garment-wide pre-mesh overflow errors name the top 3 dominating panels across the garment; and post-meshing cumulative overflow errors rank the top 3 panels among those meshed up to and including the failing panel (deterministic descending count, lexicographic ID tie-break), alongside the total, limit, and remediation advice (`increase target_edge_m ...`).
- **Measured `O(S^2)` and `domain::validate` fixes (`src/garment/template.rs`, `src/garment/domain.rs`, `examples/garment_size_bench.rs`):**
  - Replaced `O(S^2)` pairwise seam-overlap scanning and `O(P*S)` panel lookup in `GarmentTemplate::compile()` with `HashMap` indexing (preserving exact semantics for inactive/unsewn seams and self-overlaps). On Apple Silicon (`-j 2`, dev profile), `grid200` (200 panels / 1,000 seams) compile dropped from `35.66 ms` to `20.84 ms` (peak RSS `13.5` → `13.7 MiB`), and `grid800` (800 panels / 4,000 seams) dropped from `306.31 ms` to `81.76 ms` (3.75× faster).
  - Precomputed per-contour/path AABBs and segment lists in `domain::validate` to eliminate inner-loop `Vec` allocations; `quilted` (80 lines / 40 holes) `domain::validate` dropped from `3.02 ms` to `0.19 ms`, and `quilted256` (256 lines / 128 holes) dropped from `18.00 ms` to `0.76 ms` (23.7× faster).
  - On Omarchy Linux (x86-64, median of 3, `compile_ms` from the program; originally labelled Omarchy/dev profile in Round 1 notes, though `logs-v029-size-limits/bench-{before,after}.log` record `Finished 'release' profile [optimized]`): `grid200` (200 panels / 1,000 seams) `20.38` → `13.44 ms`; `grid800` (800 / 4,000) `171.60` → `51.91 ms`; `quilted` `14.57` → `14.40 ms`; `quilted256` `136.84` → `129.14 ms`; memory unchanged within 3%. In 7 interleaved reruns of the `sim` stage on a quiet Omarchy machine (`RAYON_NUM_THREADS=3`), default `codegen-units=16` release builds showed a real +20–21% `sim_ms` gap (`grid200` `468.16` → `565.99 ms`, `quilted` `213.52` → `256.24 ms`; default Rayon `198.52` → `223.67 ms` and `73.18` → `84.00 ms`) caused by rustc shifting cross-CGU inlining boundaries across 65 untouched `vbd`/`ogc`/`energy`/`math` symbols; building both with `-C codegen-units=1` eliminated the difference (`grid200` `416.76` vs `418.78 ms`, `quilted` `190.66` vs `188.47 ms`).
- **`agent_ops::segment_length` hole-edge fix (`src/agent_ops.rs`):**
  - Added a hole-edge fallback in `agent_ops::segment_length` (leaving shared `authoring::edge_length` unchanged) so `describe_seams`, `scene_summary`, and `warnings` report real lengths instead of `None` / `0 cm` for seams attached to cutout edges (`sew` does not measure hole edges because `seam_side` rejects them earlier). Covered by `agent_ops::tests::segment_length_and_describe_seams_report_hole_edges` (failed on `main` with `expected hole_bottom length 0.15 m, got None`; passes after fix).
- **Tests & verification (14–15 December 2026):**
  - Added `examples/garment_size_bench.rs`, the in-crate `garment::template::tests::post_meshing_cumulative_budget_rejects_refined_garment_at_small_budget` unit test (exercising `compile_with_mesh_budget(50_000, 100_000)` plus `assert_eq!` on `MAX_TOTAL_VERTICES` / `MAX_TOTAL_TRIANGLES`), and `tests/size_limits.rs` (9 default CPU tests + 2 `#[ignore]` heavy tests: the full 2M-vertex post-meshing budget test and the 200-panel / 1,000-seam + quilted CPU simulation test), and updated boundary constants in `tests/svg_import.rs` and `tests/sewing_audit.rs`.
  - Passed on Mac (Round 4, `1452f2c`, Apple Silicon, CPU, `-j 2`, 15 December 2026): full CPU suite across `217` suites: `1351` passed, `0` failed, `6` ignored, including the trench test that fails on Linux x86-64.
  - Passed on Mac (Round 1, Apple Silicon, CPU, `-j 2`): `cargo fmt --all -- --check`, `cargo build --locked -j 2`, all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`), and targeted tests (`agent_ops::tests::segment_length_and_describe_seams_report_hole_edges` `1/1`, `size_limits` `4/4` + `1` ignored, `svg_import` `9/9`, `sewing_audit` `16/16`, `meshing` `3/3`, `drafting_tools` `15/15`, `dxf_aama` `22/22`, `pattern_import` `7/7`, `spec_json_import` `4/4`).
  - Verified on Omarchy Linux (Round 2, x86-64, CPU): `cargo fmt --all -- --check` OK; `cargo build --locked -j 20` OK; `cargo clippy --locked --no-default-features --all-targets -j 20 -- -D warnings` OK; `cargo clippy --locked --all-targets -j 20 -- -D warnings` OK; all six `cloth-template validate` fixtures OK; `cargo test --locked --no-default-features -j 20 --test size_limits -- --ignored --test-threads=8` (`1 passed, 0 failed`); full CPU suite `RAYON_NUM_THREADS=3 cargo test --locked --no-default-features -j 20 --no-fail-fast -- --test-threads=8` across `216` suites: `1319` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, failing identically on `main` `6742fd2` with `notch=(9.5,17.4)mm`), `5` ignored. No GPU workloads were run.
  - Verified on Omarchy Linux (Round 3, x86-64, CPU, on top of `main` `ca4025b` merge `57a9366`): `cargo fmt --all -- --check` OK; `cargo build --locked -j 20` OK; `cargo clippy --locked --no-default-features --all-targets -j 20 -- -D warnings` OK; `cargo clippy --locked --all-targets -j 20 -- -D warnings` OK; all six `cloth-template validate` fixtures OK; `--test size_limits` (`10 passed, 0 failed, 1 ignored`); `--test size_limits -- --ignored` (`1 passed, 0 failed`); `--test fcraft` (`27 passed, 0 failed`); full CPU suite `RAYON_NUM_THREADS=3 cargo test --locked --no-default-features -j 20 --no-fail-fast -- --test-threads=8` across `217` suites: `1350` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified bit-for-bit identical on plain `main` `ca4025b` in `~/Developer/wt/v029-main-check` with `notch=(9.5,17.4)mm`), `5` ignored. No GPU workloads were run.
  - Verified on Omarchy Linux (Round 4, x86-64, CPU): `cargo fmt --all -- --check` OK; `cargo build --locked -j 20` OK; `cargo clippy --locked --no-default-features --all-targets -j 20 -- -D warnings` OK; `cargo clippy --locked --all-targets -j 20 -- -D warnings` OK; all six `cloth-template validate` fixtures OK; `--test size_limits` (`9 passed, 0 failed, 2 ignored`, 0.93 s / 293.14 MiB peak RSS); `--test size_limits -- --ignored` (`2 passed, 0 failed`; full 2M-vertex test alone 1.43 s / 1,113.23 MiB peak RSS); in-crate small-budget unit test (`1 passed, 0 failed`, 0.05 s / 48.71 MiB peak RSS); `--test fcraft` (`27 passed, 0 failed`); full CPU suite `RAYON_NUM_THREADS=3 cargo test --locked --no-default-features -j 20 --no-fail-fast -- --test-threads=8` across `217` suites: `1350` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified bit-for-bit identical on plain `main` `ca4025b` in `~/Developer/wt/v029-main-check` with `notch=(9.5,17.4)mm`), `6` ignored. No GPU workloads were run.
- **Limits:** DXF-AAMA internal-line simplification (`dxf_aama/template.rs`) and freehand/hole thinning (`lines2d.rs`, `shapes2d.rs`) still simplify individual imported/drawn polylines to 64 anchors, while `domain::validate` accepts up to 512 anchors per internal line.
- **Known pre-existing limitations (not changed in this branch):**
  - `src/garment/template.rs:1990-2017`: `line_folds` scans every hinge in `out.mesh.hinges` once per fold (`O(F * H)`).
  - `src/garment/template.rs:1419-1428`, `src/garment/template.rs:1935-1976`, `src/garment/template.rs:1723-1730`: `tacks` and per-panel `pin_points` have no explicit count cap in `compile()`.
  - `src/garment/template.rs:1329-1525` vs `src/garment/template.rs:1545`: `O(N * P)` / `O(N * S)` validation loops over `locked_panels`, `panel_wraps`, `flipped_panels`, `texture_offsets`, `uv_layout`, `seam_tears`, `seam_strengths`, `steam`, `inactive_seams`, `seam_folds`, `seam_zippers`, `tacks`, `line_folds`, `line_springs`, `panel_shrink`, `panel_pressure`, `strengthened_panels`, `solidified_panels`, `panel_layers`, and `deactivated_panels` run before the `MAX_PANELS` / `MAX_SEAMS` checks at line 1545.
  - `src/garment/meshing.rs:201`: `Zone::new` computes `(t[1] - t[0]).abs().max(t[2] - t[0]).max_element()`, applying `.abs()` to only the first term instead of both (so negative components in `t[2] - t[0]` can under-size the spatial grid cell).

## `.fcraft` archive and FashionCraft file identifiers (`claude/epic-dhawan-8bd163`) — 14 December 2026

Implements [fcraft.md](fcraft.md), approved by the owner on 14 December 2026. Not in v0.2.8.

- **Everything written now uses FashionCraft identifiers.** `fashioncraft-template`, `fashioncraft-pattern-clipboard`, `fashioncraft-pose`, `fashioncraft-directional-v2`, `fashioncraft-net-material-metrics`, `fashioncraft-sewing-audit`, `fashioncraft-issue-report` and the `fashioncraft.authoring` session protocol. Earlier tags are read-only aliases in one list next to each constant (`LEGACY_TEMPLATE_FORMATS`, `clipboard::LEGACY_FORMATS`, `LEGACY_POSE_FILE_FORMATS`, `LEGACY_LIGHTING_V2`, `session_protocol::LEGACY_PROTOCOLS`). The original upstream ClothCraft template tag is still readable in loose JSON; its literal appears only in `LEGACY_TEMPLATE_FORMATS` and in tests.
- **Older-builds consequence.** A project saved by this build no longer opens in FashionCraft 0.2.8 or earlier, or in ClothCraft: their template deserializer only knows their own tags. Opening an old file says so in the status line, and the first in-place save repeats it. Pose files and clipboard text are affected the same way. External session-protocol clients that check the reply's `protocol` must accept `fashioncraft.authoring`. Session snapshots (`snapshot`, and the `session` in `open`'s reply) carry the template as it is now: `format` is `fashioncraft-template`, and fabrics may carry `provenance`. A client that pins the old tag, or rejects unknown fabric keys, breaks.
- **Saved drapes survive the rename.** `mesh_signature` hashes the template including its tag, so `fitting::signature_matches` also tries each legacy tag for loose JSON. `.fcraft` accepts only the current tag. Files with the original upstream tag previously failed this check ("Stale fitting cache"); they now keep their drape.
- **`.fcraft`** (`src/fcraft.rs`): a deterministic ZIP with `mimetype`, `manifest.json`, `project.json`, `cache/` (state as raw little-endian f64/u32), `assets/` and a CPU-drawn 2D `preview.png`. Every entry is checked by size and SHA-256; unsafe names, links, duplicates, encryption, oversize declarations, newer `min_reader_version` and legacy identifiers are refused. A bad or mismatched cache is dropped with a warning. Opens extract assets into a new 0700 folder below `open-archives` in the session folder (not the OS temporary folder, which the OS may clean while a project is open); the folder is kept only once the open fully succeeded, and a lock file marks it in use. Desktop startup removes such folders older than three days whose lock is free. The opened project keeps the verified asset bytes in memory (1.07 MB for the mannequin T-shirt; bounded by the asset budget), and every save writes back any extracted file that is missing or changed from them, so saving needs neither the extracted files nor the archive; a relinked avatar or image outside the folder wins. Saves, the recovery snapshot included, copy their assets next to themselves, so cleaning a folder never breaks a snapshot. Limits: 512 MiB per entry, 512 MiB of assets per open (what one open can write to disk), 1 GiB in all. Desktop: Save As "FashionCraft archive", Open and the Library accept it, Ctrl+S keeps the format. Agent: `save_project` with a name ending `.fcraft`. JSON stays the default.
- **Fabric provenance**: `preset`, `measured` (the measurements, their SHA-256 and the SHA-256 of the fitted values; stored values stay authoritative, a measurement/hash mismatch only warns on open) or `custom`, with `edited` derived on save. Picking another preset and then editing values records the picked preset (`edited: true` on save), not the fabric's previous one. Read leniently: an unknown kind or a malformed value loads as unknown provenance with a warning and is not written back; unknown fields are ignored. Excluded from the drape signature. Commands from agents and the session protocol cannot set it (`#[serde(skip)]`).
- **New crates**: `zip` 8.6 (MIT, deflate only) and `sha2` 0.10.9 (MIT OR Apache-2.0); see `THIRD_PARTY_NOTICES.md`. One shared line changed because of them: `garment/svg_import.rs` `e.as_ref().iter()` → `e.iter()` (same bytes; the call became ambiguous).
- **Fixtures**: `tests/fixtures/legacy-projects/` holds projects written by `v0.2.8` and by upstream ClothCraft `6e5bab1`, generated with each build's own `cloth-fit` (README there). Historical fixtures were not rewritten.
- **Limitations**:
  - `.fcraft` always bundles the avatar file; there is no bundled-only writer option yet (the reader accepts `avatar.bundled`).
  - No operating-system file association for `.fcraft` (macOS UTI, Windows registry) yet.
  - `CLOTHCRAFT_*` environment variables are unchanged.
  - `fabric_kit::Measurements` denies unknown fields and is now part of the saved format: adding a field to it needs a reader that accepts unknown fields or a version bump.
  - The preview shows outer outlines on the 2D board only, no drape.
  - Extraction folders stay until a later desktop start finds them older than three days and unlocked; the CLI and the agent server never clean them. An open archive's assets stay in memory while it is open. Extracted files removed while open come back at the next save; until then a recompile that reads them fails naming the file.
  - A deflate bomb is bounded by the 512 MiB asset budget per open, not by a compression-ratio limit.
  - The Library's empty Garments shelf still says "(.json)": changing that string needs its Spanish and Chinese translations.
  - Assets are stored byte for byte, so metadata inside imported files (photo EXIF, exporter headers) travels with the archive.
- **Garments started on an opened avatar** (15 December 2026): File > New, the Home starts, the presets, `draft_garment` and `garment_spec` with `replace` built the new project without the opened assets, so it could not be saved once the extracted files went away. They now go through `FittingProject::basic_on_avatar_of`. Tests: `a_garment_drafted_on_an_opened_avatar_still_saves_without_the_extracted_files` (failed before the fix) and `home::tests::a_garment_started_on_an_opened_avatar_keeps_its_files`.
- **Verification (14 December 2026, macOS arm64, CPU only, on the final tree with assets kept in memory for saving (15 December); shared target with this worktree's own crate hash, `CARGO_INCREMENTAL=0`, `-j 2`, two test threads):**
  - `cargo fmt --all -- --check` and `cargo build --locked -j 2` pass.
  - CPU suite `cargo test --locked --no-default-features --no-fail-fast -j 2 -- --test-threads=2`: `216` test suites, `1342` passed, `0` failed, `4` ignored; `tests/fcraft.rs` 29/29. This is the no-GPU feature set, so the count differs from the default-feature totals of other entries.
  - Default-feature desktop tests the CPU suite skips, `cargo test --locked --lib --bin fashioncraft -j 2 -- --test-threads=2 --skip gpu --skip worker:: stage_settings appearance svg fabrics_ui documents_ui`: lib 2 passed, desktop binary 42 passed, `0` failed.
  - `cargo clippy --locked --all-targets -j 2 -- -D warnings` passes with and without `--no-default-features`.
  - `cloth-template validate` passes for `two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels` and `partial-chain`.
  - Found and fixed by earlier runs: a `///` comment on a `Command` variant field broke `agent_edit`'s source-reading schema parser (it is now a plain comment), and the measurements carried for fabric provenance made `BasePending` too large for clippy (now boxed).

## Agent docs present the project as FashionCraft — 14 December 2026

Agent-entry docs (`AGENTS.md`, `AI_START_HERE.md`, `CONTRIBUTING.md`, `ROADMAP.md`, the
contributor kit) no longer present this repository as ClothCraft or send agents to the
upstream Rust-rewrite claim process (archived in
[`history/clothcraft-rewrite-coordination/`](history/clothcraft-rewrite-coordination/README.md)).
Serialized identifiers and the docs that describe them were changed by the `.fcraft` task
above, which makes newly saved files use `fashioncraft-*` names while legacy `clothcraft-*`
names keep being read from old files. Dated research notes that say "ClothCraft" describe the
project as it was then.

## v0.2.8 release candidate composition (`t3/v028-rc3`) — 13 December 2026

`t3/v028-rc3` is `t3/v028-rc` (`0688339`) with three changes:

- **DXF grading rounds 6 and 7 are not part of v0.2.8.** The round 6 merge `8747dc0` is reverted (`d8c2a99`), so every DXF-AAMA / ASTM and grading file is identical to round 5 (`17a121d`). Rounds 6 (`19d95ac`) and 7 (`0776cd7`) failed separate review with geometric regressions against round 5.
- **Superimpose `#42` is not part of v0.2.8.** `916133e`, `6338ef7` and `d8c45f2` are reverted in one commit (`da07fd6`). See the D2 section below.
- **Delete rounds 4 and 5** (`a4f9b50`, `c73f851`) are merged (`8035d7d`). Dragging a Bézier handle, an internal-line anchor or handle, or an already selected internal line keeps the boundary and seam selection. Dragging an unselected internal line selects it as a click would.
- **Known limitations of round 5 grading with a `.rul` table** (`prepare_with_rules`). Each was confirmed by the round 6 tests, which fail on `17a121d`:
  - Re-importing a graded DXF exported by FashionCraft, whose smooth curves tag most samples with `# n`, splits those curves into short straight segments. It can also leave out a seam allowance, as on `production_tshirt` `edge_8` and `edge_1`.
  - A notch on or within about 1 mm of a moving interior grade point can shift.
  - A concave corner graded only on the cut line (layer 1) can snap to an adjacent curve sample. A probe measured 0.725 mm, with its allowances lost.
  - A layer-1 rule off the outer cut ring is projected onto the sew outline without a note.
- **Limitations of the Delete rounds** (separate review of `c73f851`):
  - Dragging the edge of a hole (`Part::Path` on a hole) leaves an earlier boundary and seam selected, even from another piece. Delete then removes that seam. Ctrl+Z restores it.
  - Dragging an already selected internal line keeps an open 2D context menu or seam card. While the menu is open, it blocks Delete and the other shortcuts until Esc or a click elsewhere.
- **Resuming reverted work in v0.2.9:** the reverted commits stay ancestors of this branch. Merging `t3/v028-dxf-r7` or `t3/v028-d2-r4` as they are would apply only their last delta. Revert `d8c2a99` or `da07fd6` first, or rebuild those branches on the new base.
- **Verification (13 December 2026, macOS arm64, CPU, at `7d79a7c`):**
  - `cargo fmt --all -- --check`, `cargo build --locked -j 2` and the `--strict-complete` i18n check all pass.
  - The full CPU suite passes: `cargo test --locked --no-fail-fast -j 2 -- --test-threads=2`, `216` test suites, `2258` passed, `0` failed, `33` ignored.
  - `cargo clippy --locked --all-targets -j 2 -- -D warnings` passes, with and without `--no-default-features`.
  - No GPU was used. Linux was not rerun on this exact tree.

## v0.2.8 D1: community interface fixes (#55, #56, #43, #48) (`t3/v028-d1-interfaz`) — 12 December 2026

Implemented on `t3/v028-d1-interfaz` from `main` (`e8b0769`) without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1), adding tools, or altering cloth physics:

- **Delete for `CutAndSew` seams and 2D internal lines/shapes (#55, #56; `src/authoring.rs`, `src/atelier/selection.rs`, `src/atelier/board.rs`, `src/atelier/authoring_ui.rs`, `src/atelier/drafting_ui.rs`, `src/atelier/sewing_ui.rs`, `src/atelier/seams_ui.rs`, `src/atelier/seam_walk.rs`, `src/atelier/camera_views.rs`, `src/atelier/agent_tools.rs`, `src/agent_headless.rs`, `src/atelier.rs`, `tests/cut_and_sew.rs`, `tests/drafting_tools.rs`, `docs/authoring.md`):**
  - Added `authoring::DeleteSelection` and `authoring::delete_command` in `src/authoring.rs` so the transaction layer owns Delete target resolution in specificity order: selected boundary first (the selected seam if it belongs to that boundary, otherwise its single seam, otherwise an unsewn internal line/shape via `Command::RemoveLine`; unsewn outer edges and ambiguous multi-seam boundaries resolve to `None`), then an explicitly selected seam (`Command::RemoveSeam`) when no boundary is selected, then a deletable remembered contour point (`Command::RemovePoint` in `Tool::Edit`), and finally selected panels (`Command::RemovePanels`) only when no boundary, seam, remembered contour point (`anchor`), or board point selection is active.
  - Wired keyboard `Delete` / `Backspace` (outside text fields, drafting, guides, graphics, and 3D trace pen; panel deletion restricted to `Tool::Edit` / `Tool::Place`), `Edit › Delete` (`CommandId::DeletePieces`, with no fallback to `RemovePanels`), and the 2D selection right-click context menu (`show_board_context_menu` with **Delete**) through `resolve_delete_for` / `execute_delete_resolution` -> `authoring::delete_command`, propagating rejected `RemoveSeam` edits as `Err(status)` instead of reporting success. When a remembered contour point is blocked (`delete_blocked`), an outer edge or ambiguous multi-seam edge is selected, or nothing can be deleted, Delete (and refused 2D context menus) refuses the edit and writes the reason to `status` instead of deleting a piece or closing silently.
  - Cleared stale `edge` / `selection.seam` / `seam_card` / `board_menu` when clicking anchors or empty 2D canvas, dragging contour points/segments (`focus_point_drag`), already-selected piece bodies (`focus_body_drag`), or piece rotation handles (`Part::Rotation` via `focus_edit_drag_for_part`), switching tools (`begin_tool_switch`), creating and selecting an internal line/shape (`drafting_ui.rs`), selecting pieces via 2D/3D marquee, **Select all**, **Invert selection**, paste, or agent `select` (`agent_tools.rs` / `agent_headless.rs`). Dragging Bézier handles (`Part::Handle`), internal-line anchors/handles (`Part::LineAnchor` / `Part::LineHandle`), or an already-selected internal line (`Part::Path`) preserves `edge` and `selection.seam` (handles/line-anchors close only `seam_card` and `board_menu`), while dragging an unselected internal line (`Part::Path`) selects that line and its seam at the cursor parameter `t` (`seam_at_boundary`) via `select_boundary_without_sewing_draft`. Updated **Walk seam** (`seam_walk.rs`) and tear actions (`seams_ui.rs`) via `select_seam_in`, which preserves the currently selected panel and points `edge` to its matching side when it already belongs to the seam (falling back to side A otherwise). Right-clicking in `Tool::Sew` (normal, M:N, and Free sewing) opens the 2D context menu via `select_boundary_without_sewing_draft` without modifying the in-progress sewing draft, computing the cursor parameter `t` along both outer edges and internal lines (`board_context_menu_parameter`).
- **Per-piece appearance isolation by default (#43; `src/atelier/fabrics_ui.rs`, `src/atelier/texture_ui.rs`, `src/atelier/authoring_smoke.rs`, `docs/fabric-appearance.md`):**
  - Extracted `FabricDraft::for_panel` (defaulting `this_piece_only: true`) and `appearance_apply_command` so editing appearance with a piece selection isolates a fabric copy (`Command::PanelFabricAppearance`) on first edit while leaving unselected pieces on the original shared fabric untouched; unchecking **This piece only** / **Selected pieces only** still edits the shared fabric for all pieces. Unchanged appearance applies remain a no-op.
  - Updated `texture_ui.rs` texture repeat/turn edits to use `Command::PanelFabricAppearance` (always applying only to the selected piece, cloning a shared fabric on first edit; clarified in `texture_ui.rs` UI text and `docs/fabric-appearance.md`) and `authoring_smoke.rs` `AppearanceProbe` to read the active panel's fabric ID. Physics, compiled mesh, live drape state, undo (re-sharing the original fabric), and Save/Open round-trip are preserved.
- **Decorative zipper wording and functional seam zipper hint (#48; `src/atelier/window_tools.rs`, `src/atelier/menus.rs`, `src/atelier/commands.rs`, `src/atelier/trims_ui.rs`, `src/atelier/i18n.rs`, `scripts/zh_cn/zh/v028_d1.tsv`, `src/atelier/chinese.rs`, `docs/trims.md`):**
  - Relabeled `CommandId::AddZipper` in Trims toolbar, menu, command descriptor, and segment trims inspector to **Decorative zipper** (`Cremallera decorativa` / `装饰拉链`), keeping key `"trims.zipper"` and adding no new tool.
  - Updated tooltips and hints to clarify it adds a decorative single-edge zipper and explain how to create a functional seam zipper (sew the two edges, select the seam, and enable **Zipper** in its properties), with full Spanish and Simplified Chinese translations (`3689 / 3689` strict-complete across D1 strings, `0` fallbacks).
- **Verification (13 December 2026, Linux CPU):** Passed `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3689 / 3689`, `0` fallbacks), `cargo clippy --locked --all-targets -j 20 -- -D warnings`, `cargo clippy --locked --no-default-features --all-targets -j 20 -- -D warnings`, `cargo build --locked -j 2`, and the full CPU test suite `RAYON_NUM_THREADS=3 cargo test --locked -j 20 --no-fail-fast -- --test-threads=8` (`216` suites, `2232` passed, `2` failed — solely the two known Linux baseline drape failures `trench_closes_seams_and_holds_collar_on_man_medium` and `the_bomber_and_the_raglan_hoodie_close_every_seam_on_the_cpu` — `31` ignored; no GPU used).
- **Limits:** right-clicking empty 2D canvas or an unselected piece body keeps opening the radial tool wheel; `CommandId::DeletePieces` retains its stable registry key `"edit.delete"` and still requires a document selection; keyboard `Delete`/`Backspace` restricts panel deletion to `Tool::Edit` and `Tool::Place` while `Edit › Delete` permits panel deletion when only panel(s) are selected.

## v0.2.8 geometry D2: Free sewing corner snapping (`t3/v028-d2-geometria`) — 12 December 2026

Fixes one community geometry issue on `t3/v028-d2-geometria` (from `e8b0769`) without changing serialized formats, adding tools, or altering physics:

- **Superimpose Over, Under, and Side (`#42`) is not part of v0.2.8.** Four rounds on this branch (`916133e`, `6338ef7`, `d8c45f2`, `e0cbab5`) were reverted or left out after separate review: they flipped pieces sewn to near-straight seams and internal lines, and moved an already placed band collar 68 mm off its seam while reporting success. `src/garment/transfer.rs` and `src/atelier/activation_ui.rs` are identical to `v0.2.7`; `tests/superimpose.rs` is removed with them. The issue stays open for v0.2.9.
- **Free sewing corner snapping (`#44`; `src/atelier/sewing_ui.rs`, `src/atelier/board.rs`, `src/atelier/edges_3d.rs`, `docs/documents-and-sewing.md`):**
  - Added `sewing_ui::{boundary_corners, boundary_parameter_for, resolve_partial_range}` so Free sewing (`Tool::Sew` with `partial = true`) clicks — and dragged partial-range handles — within the existing screen-pixel point-snap radius (`board::SNAP_POINT_PX = 10.0 px`, when `board.snap_pattern` is enabled) of any internal-shape anchor or outer/hole contour corner snap to that corner's exact normalized rest arclength, while clicks outside that radius stay unsnapped.
  - On closed internal shapes (kept as a single `InternalLine` with `closed: true`, never split), `resolve_partial_range` resolves the closing corner (`0.0` / `1.0`) to the shorter arc so selecting any consecutive pair of corners (including the closing side in either click order) yields that exact side (`≤ 1e-9 m`).
  - Matched `board_hit` and `edges_3d` hit radii to `SNAP_POINT_PX` during Free sewing and kept clicks within `SNAP_POINT_PX` of an in-progress boundary's corners on that boundary rather than jumping to an adjacent contour edge.
  - **Limits:** corner snapping uses the authored anchors of the picked boundary (outer/hole endpoints and internal-line `points`); intermediate Delaunay vertices are not snap targets.
- **Verification (12 December 2026, branch tip `fbca420`, which still included Superimpose round 1 and `tests/superimpose.rs`; the v0.2.8 candidate is verified in the section at the top):** Passed `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3675 / 3675` entries, `0` fallbacks), `cargo clippy --locked --no-default-features --all-targets -j 8 -- -D warnings`, `cargo clippy --locked --all-targets -j 8 -- -D warnings`, and the full CPU test suite `cargo test --locked --no-fail-fast -j 8 -- --test-threads=4` (`217` test suites, `2202` passed, `2` pre-existing Linux baseline failures on `e8b0769` [`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, `garment_spec_v3::the_bomber_and_the_raglan_hoodie_close_every_seam_on_the_cpu`], `31` ignored; no GPU used).

## v0.2.8 DXF-AAMA / ASTM curved-outline grading, Round 5 (`t3/v028-conf-dxf-real-r4`) — 13 December 2026

Follow-up commit on `t3/v028-conf-dxf-real-r4` (from `6f37224`) fixing coincident layer-14/layer-1 grade-rule handling and bounding cut-only fallback projection:

- **Layer-1 grade points on the sew line (`src/garment/dxf_aama/template.rs`, `src/garment/grading/dxf.rs`):** when `piece.sew.is_some()` and a layer-1 (`BOUNDARY`) grade point lies on the sew line (`<= GRADE_SPLIT_TOL_M` / `MATCH_M = 0.05 mm`, as occurs when a CAD writes a coincident layer-14 sew line and places interior curve grade rules only on layer 1), both `convert_with_rules` and `grading::dxf::attach` now treat it as a direct outline grade point just like layer 14 rather than sidelining it into `cut_only_candidates` / `on_cut`. Processing is ordered deterministically by layer priority (`14 > other outline layers > 1`): if layer 14 also places a rule at the same sew position, layer 14 wins (silently when both rules agree, and emitting a piece note when they differ).
- **Bounded cut-only fallback projection (`src/garment/dxf_aama/template.rs`, `src/garment/grading/dxf.rs`):** only layer-1 grade points that lie off the sew line (`> 0.05 mm`) enter `cut_only_candidates` / `on_cut`. When no non-layer-1 outline grade rules exist, each projected cut-line point is now bounded by `cut_projection_limit` — the mitered local seam allowance between the sew ring and cut ring (with the same `8×` miter cap as `markings::cutting_contour`) plus `CUT_PROJECTION_TOL_M = 2 mm` — so stray or distant cut-line points cannot snap onto unrelated sew vertices (counted as unused in `attach`, and suppressing the cut-line fallback note if zero points match).
- **Tests & documentation (`tests/grading.rs`, `docs/dxf-aama-astm.md`, `docs/grading.md`):** extended `imported_cad_curved_outline_grades_within_tolerance_of_cad_arc_length_reference` with `coincident_sew14_layer1_interior_{with,without}_rules` (coincident layer-14 sew and layer-1 cut lines, corners on both layers 1 & 14 including a zero-growth rule at the far curve end, 2 interior curve points on layer 1 only deviating `>= 5 mm` from linear interpolation, and a graded slit notch on layer 4 inside the span; fails on `6f37224` at `7.98 mm` worst point / `-3.91 mm` perimeter in `Size1` and `6.27 mm` / `+2.37 mm` in `Size3`; passes on Round 5 at `0.03–0.16 mm` worst point and `0.0007–0.0407 mm` perimeter error with and without `.rul` in `prepare`), and added `layer14_wins_over_layer1_on_coincident_sew_and_notes_conflict` and `cut_only_grade_projection_respects_local_allowance_distance_limit`.
- **Verification (13 December 2026):** `cargo fmt --all -- --check`, `cargo clippy --locked --no-default-features -j 6 --all-targets -- -D warnings`, and `cargo clippy --locked -j 6 --all-targets -- -D warnings` all exit `0`; full CPU suite (`RAYON_NUM_THREADS=2 cargo test --locked -j 6 --no-fail-fast -- --test-threads=3`, log `~/Developer/eval/omarchy/f3-graduado/checks-r5.log`) ran `216` test suites with `2212` passed, `2` failed (exclusively the two known Linux baseline failures on `e8b0769`: `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` and `garment_spec_v3::the_bomber_and_the_raglan_hoodie_close_every_seam_on_the_cpu`), `31` ignored (`22/22` `dxf_aama`, `26/26` `grading`, `3/3` `dxf_aama_ui`, `1/1` doctest; no UI/i18n strings changed; no GPU used).

## v0.2.8 DXF-AAMA / ASTM curved-outline grading (`t3/v028-conf-dxf-real-r4`) — 13 December 2026

Implemented on `t3/v028-conf-dxf-real-r4` (from `t3/v028-conf-dxf-real-r3` `9fb6e6a`), resolving curved-outline grading drift introduced when piecewise cubic fitting (`fit_span`) replaced raw-segment fallback on long CAD curves:

- **All outline-grade layers split on moving rules (`src/garment/dxf_aama/template.rs`):** updated `convert_with_rules` to accept every non-notch, non-internal, non-cutout outline grade layer (matching `grading::dxf::attach`: layer 14 sew, legacy layer 5, point layers 2/3/13, layer 1 without allowance, plus cut-line layer-1 fallback projected onto the nearest raw sew vertex when a separate sew line carries no rules of its own), still splitting only when an active `.rul` table gives non-zero growth in at least one size.
- **CAD arc-length-interpolated curve grading & adaptive de Casteljau refinement (`src/garment/grading/dxf.rs`):** in `attach`, reconstructed the CAD arc-length-interpolated growth field on every vertex of the raw sew outline (linear by arc length between neighbouring tagged raw vertices, matching `tag_line` and `apply::point_deltas`), upgraded intermediate `fit_span` vertices when an unsplit moving grade point makes their CAD growth differ from proportional interpolation, and fitted each curved boundary's `Target::Curve` rule via Gauss-Newton (`fit_curve_bump`) against the CAD-graded samples projected onto the base cubic (preserving zero-growth and rigid-motion invariance while removing `(t - u(t))` Bézier parameterization drift). When a single symmetric curve bump still leaves a geometric residual over tolerance (`0.15 mm` on CAD curves without dense curve-rule tags, `0.40 mm` on densely tagged exported cubics), `attach` refines unsewn curved edges via exact de Casteljau subdivision (`split_cubic_edge` / `cubic_split_is_clear`) while preserving base-size geometry, seam allowances, and notch keepouts.
- **Synthetic reproduction tests (`tests/grading.rs`, `docs/dxf-aama-astm.md`, `docs/grading.md`):** added `imported_cad_curved_outline_grades_within_tolerance_of_cad_arc_length_reference` (handmade 96-sample smooth asymmetric curve between two turn points with 2 interior moving grade points across `Size1`/`Size2` base/`Size3`, verified across layer 14, layer 1, layer 5, cut-only layer 1, and `prepare` without rules; fails on `9fb6e6a` at `0.84–7.47 mm` worst point and up to `2.31 mm` perimeter error; passes on `t3/v028-conf-dxf-real-r4` at `0.07–0.16 mm` worst point and `0.001–0.043 mm` perimeter error) and `graded_cad_curve_with_notch_preserves_notch_and_accuracy`.
- **Verification (13 December 2026):** `cargo fmt --all -- --check`, `cargo clippy --locked --no-default-features -j 6 --all-targets -- -D warnings`, and `cargo clippy --locked -j 6 --all-targets -- -D warnings` all exit `0`; full CPU suite (`RAYON_NUM_THREADS=2 cargo test --locked -j 6 --no-fail-fast -- --test-threads=3`, log `~/Developer/eval/omarchy/f3-graduado/checks3.log`) ran `216` test suites with `2210` passed, `2` failed (exclusively the two known Linux baseline failures on `e8b0769`: `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` and `garment_spec_v3::the_bomber_and_the_raglan_hoodie_close_every_seam_on_the_cpu`), `31` ignored (`22/22` `dxf_aama`, `24/24` `grading`, `3/3` `dxf_aama_ui`, `1/1` doctest; no UI/i18n strings changed; no GPU used).

## v0.2.8 DXF-AAMA / ASTM commercial pattern CAD interoperability (`t3/v028-conf-dxf-real-r3`) — 12 December 2026

Implemented on `t3/v028-conf-dxf-real-r3` (from `1d0bd72` with `main` `e8b0769` merged), resolving commercial pattern CAD interoperability issues (verified against handmade fixtures and a private interoperability test in a commercial pattern CAD; no vendor files or code were copied):

- **Review-to-add geometry & meshing invariant (`src/garment/polygon.rs`, `src/garment/dxf_aama/template.rs`, `src/garment/dxf_aama/read.rs`):** extracted `PolygonPattern::validate_for_build` / `validate_geometry` so `template::convert_with_rules` runs the exact same geometric checks as `PolygonPattern::build` (`compile`). Kept shared `domain::validate` identical to `e8b0769` (forbidding only touching or crossing, so existing saved non-imported projects with an internal line 0.05 mm from the outline keep compiling unchanged) and applied `MIN_LINE_CLEARANCE_M = 0.0001` (0.1 mm) exclusively in the DXF importer (`dxf_aama::template`), together with the default 25 mm `PolygonPattern::build` check at the end of `convert` (dropping only offending internal lines with the real mesher error, or rejecting the piece if its bare contour fails default meshing). Open internal lines whose endpoints fall on the outline or a cutout rim (within 0.15 mm) are pulled inward along the line by 1 mm (10 % of length if shorter than 10 mm) with a piece note (documented limitation in `docs/dxf-aama-astm.md`). Lines that still touch, cross, or pass within 0.1 mm of an outline, cutout, another line, or themselves (and invalid cutouts) are left out with a note naming the line; self-intersecting or degenerate outlines are rejected in review with the exact reason. `template::prepare_with_rules` / `prepare` names the failing piece in errors. Closed polylines repeating their first vertex drop the duplicate closing vertex in `read.rs`.
- **Piecewise cubic curve fitting, moving-only grade-point splits & notch preservation (`src/garment/curvefit.rs`, `src/garment/dxf_aama/template.rs`, `src/garment/grading/rul.rs`, `src/garment/grading/dxf.rs`, `src/atelier/dxf_aama_ui.rs`, `src/bin/cloth-template.rs`):** added `fit_cubic_with_worst` and recursive `fit_span` in `boundaries()` splitting long curves between split points at the sample of largest error within `FIT_ERROR_M = 0.1 mm` and `FIT_LENGTH_M = 0.02 mm`. Added `RuleTable::rule_moves`, `template::convert_with_rules`, and `template::prepare_with_rules` (wired through `ImportUi` — refreshing reviews when toggling the `.rul` checkbox — and `cloth-template dxf-inspect`): interior outline grade-rule points (layer 14 when a sew line is present, else layer 1 or 14, within `0.05 mm`) split curves **only** when a `.rul` rule table is active and the rule moves in at least one size. Without a `.rul` table, or when a rule has zero growth in all sizes, curves stay piecewise cubic between turn points and the piece notes how many interior outline grade-rule points were ignored; `grading::dxf::attach` likewise skips stationary non-turn curve points so they neither pin curve-fit splits to zero nor distort curve rules. Projected notch keepouts keep interior fit-splits outside each notch's `end_clearance`, with a neighbouring-boundary fallback at non-turn splits that records how many millimetres a displaced notch moved; dropped notches report the actual reason returned by `markings::validate_notch`.
- **Point-layer grade rules, `# -1`, and 40-char rule table cap (`src/garment/dxf_aama/mod.rs`, `read.rs`, `write.rs`, `src/garment/grading/mod.rs`, `rul.rs`, `dxf.rs`, `src/atelier/dxf_aama_ui.rs`, `src/bin/cloth-template.rs`):** `GradePoint` carries its numbered DXF `layer`. `read` accepts `# n` (including negative IDs such as `# -1`) on layers 1–5, 8, 11, 13, 14 and 80–83 so rule numbers never leak into cutting notes or layer 15; `grading::dxf::export` writes each `# n` on its point's own layer (14 sew and cutout sew, 1 cut or outline without allowance, 11 cutouts, 8 internal lines, 4 notches) while keeping the horizontal grade reference line on layer 5; `attach` handles layer-1/14 repetition without seam allowance cleanly, ignores internal/cutout rules with a note as before, and still accepts legacy layer-5 exports. `rul::table_name` caps exported table names at `MAX_NAME_LEN = 40`, and `attach` trims longer external `.rul` table names to 40 characters with a note.
- **Commercial-name cleanup & tests (`docs/dxf-aama-astm.md`, `docs/grading.md`, `tests/dxf_aama.rs`, `tests/grading.rs`, `tests/fixtures/dxf-aama/handmade-cad-grading.{dxf,rul}`):** merged `main` (`e8b0769`, including `4ca8bde`) and verified no removed commercial application names remain in docs, code, or tests. Added Round 3 falsifiable regression tests covering dense `# n` curve points without `.rul`, with one moving interior rule, and with zero-growth rules, plus non-imported 0.05 mm internal-line compile compatibility and DXF-importer 0.1 mm clearance enforcement. Restored `dxf_with_its_rule_table_comes_back_graded` (matching `main` `e8b0769` verbatim) and `graded_garment_with_long_name_exports_and_reimports` to `prepare(...)` without a rule table; only the Round 2 test `curved_outline_with_interior_grade_rules_grades_each_point_accurately` uses `prepare_with_rules(..., Some(&table))`, because Round 2 unconditionally split curves on outline grade points without a `.rul` whereas Round 3 splits only on moving grade points from a rule table (all thresholds unchanged).
- **Verification (12 December 2026):** `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3675 / 3675`, `0` fallbacks), `cargo clippy --locked -j 8 --all-targets -- -D warnings`, and `cargo clippy --locked --no-default-features -j 8 --all-targets -- -D warnings` all clean; full CPU suite (`cargo test --locked -j 8 --no-fail-fast -- --test-threads=4`, `RAYON_NUM_THREADS=2`) ran `216` test suites with `2208` passed, `2` failed (exclusively the two known Linux baseline failures on `e8b0769`: `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` and `garment_spec_v3::the_bomber_and_the_raglan_hoodie_close_every_seam_on_the_cpu`), `31` ignored (`22/22` `dxf_aama`, `22/22` `grading`, `3/3` `dxf_aama_ui`, `1/1` doctest).

## v0.2.8 Linux drape divergence: bomber neck band joined off the shoulder (`t3/v028-linux-drape`) — 12 December 2026

On `main` `e8b0769`, `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` (V-notch mouth 9.5 mm, at least 10 asked) and `garment_spec_v3::the_bomber_and_the_raglan_hoodie_close_every_seam_on_the_cpu` (the bomber's `shoulder-right` 12.4 mm open, under 10 asked) failed on Linux x86-64 (this machine and the CI's ubuntu-24.04) and passed on an Apple M1, each deterministic on its own platform with any number of Rayon threads. This branch fixes the bomber's; the trench's still fails on Linux (see Limitations).

- **Where the platforms part (`examples/drape_divergence_probe.rs`, `--dump`):** bitwise hashes of every stage, compared between the two machines. The avatar, the mesh topology and every 2D piece but one agree; the trench's `collar-upper` outline differs (its crescent is drawn with `sin`, `cos` and `asin`), and the 3D starting positions of almost every piece differ (`PanelWrap::bend` places them with `sin` and `cos`). The platforms' maths libraries round those functions differently in the last binary digit, so the solver starts from inputs some 1e-16 apart. It is not a solver difference.
- **Why the last digit matters (`--seed N --amp A`):** seeded uniform noise of 1e-9 or 1e-6 m on the starting positions moves the results as far as the platforms do: the trench's right V-notch mouth from 3.3 to 59 mm, the leather bomber's widest seam from under 4 mm to 36.2 mm. Seams start far apart (the trench's shoulders 56–57 cm, the bomber's 36 cm, a blazer's 40 cm) and close within two or three implicit steps that do not converge; where three or four pieces meet, which corner ends on which side of the others turns on those digits, and the contact barrier then keeps a corner caught. `--trace` and `--inactive` located each case: with the neck band left unsewn the bomber closes from every start; in the stuck runs a corner of `collar-back` lies 1.2–3.3 mm from the midpoint of the open shoulder gap.
- **Neck bands (`src/garment_spec/outerwear.rs`):** a neck band over set-in sleeves (`collar: band_rib` or `stand`) is now joined off the shoulder: its back piece runs `NECK_BAND_JOIN` (3 cm) past each shoulder onto the fronts' neckline (`split_neck_join` cuts the front's neckline curve there with no change of its shape, as `neck-join-right` / `-left`), so no band corner sits at the neck point where the shoulder seam closes, and it starts a layer (`NECK_BAND_OUT` = `LAYER_GAP`, 12 mm) out from its host's surface, concentric with it (`band_set` takes the offset). The fronts gain one neckline vertex and the bands their lengths along the new chains; seam ids are unchanged. Raglan necklines (their bands meet the sleeves' tops, not a shoulder seam), hem bands and capes (no wrap) are built as before and drape bit for bit as on `main`: started out, a raglan jumpsuit's band held a raglan seam 25 mm open on one start, so it is not. Tailored coats are built exactly as on `main`.
- **Tests:** `trench_closes_seams_and_holds_collar_on_man_medium` is now `drape_trench` (measure) plus `TrenchDrape::assert_holds` (the same checks, thresholds and order), unperturbed as before. The perturbations were fixed before any was draped: seeds 1–8 at 1e-9 m and at 1e-6 m (`PERTURBATIONS`, splitmix64). New in the default suite: `a_nylon_bomber_closes_every_seam_under_seeded_perturbations` (one start, about a minute of CPU). `#[ignore]`, printing a table of every start: `neck_bands_under_all_seeded_perturbations` (5 garments × 17 starts, 1415 s; asserts the nylon bomber) and `trench_guard_under_seeded_perturbations` (Man and Woman × 17; asserts nothing). `examples/drape_divergence_probe.rs` (`--dump`, `--seed/--amp`, `--trace`, `--inactive`, `--ramp`) reproduces every figure here.
- **Neck bands over the seventeen starts (widest seam after 0.5 s; starts over 10 mm, median):** leather bomber `main` 5 (4.00 mm; up to 36.2) → 1 (3.44 mm); nylon bomber 2 (3.48; up to 97.7) → 0 (3.50; at most 3.62); stand-collar jacket 4 (3.49; up to 126.8) → 1 (3.12); raglan stand-collar bomber and raglan rib-necked jumpsuit 0 → 0, identical.
- **Limitations (open):** the common cause is unchanged: seams that start 22–57 cm apart close within two or three implicit steps that do not converge, and where several pieces meet a corner can end on the wrong side. Over the seventeen starts the leather bomber still holds `shoulder-right` 14.2 mm open on one (seed 7, 1e-6 m) and the stand-collar jacket `shoulder-left` 93.5 mm on one (seed 4, 1e-9 m). **The trench coat is still fragile on Linux x86:** unperturbed, Man's right V-notch mouth is 9.5 mm (10 asked), so `trench_closes_seams_and_holds_collar_on_man_medium` keeps failing on Linux CI (it passes on the M1, 41.6 mm). Over its 34 starts on `main` every check of the guard held on 24 (Man 12/17, Woman 12/17); the V-notch failed on 3 (Man's right mouth 3.3–58.1 mm), the collar's turn-down or wings on 2, a lapel on 2, a sleeve's front seam (the back's corner caught at the underarm junction between front and sleeve) stayed 4.3–9.5 mm open on 3 Woman starts (one of them unperturbed), and the comfort peak passed 50 kPa on 3. The app's seam ramp (`sdf_arrange::SEAM_RAMP_STAGES`) is not the lever: stretched ×1/×2/×4 it left two of seven stuck bomber starts at 90–171 mm, and on the trench (forced on; `open_seam_mask` leaves lapel coats out) it closed Man's stuck sleeve but left Woman's collar standing (drop 1.9 mm). Making the starts portable (a platform-independent `sin`/`cos`) would make the platforms agree, not the drape robust; it is left for a separate change.
- **Tried and not kept — interfaced lapels and upper collar (evidence for v0.2.9):** with `lapel-*` and `collar-upper` in `strengthened_panels` (the existing 10x on stretch, shear and bending a waistband uses), the trench's collar and lapels settled the same way on all 34 starts (V-notch 13.8–63.4 mm, collar drop 22.6–41.1 mm, lapels 0.4–87.2° and outside their fronts), but every check held on only 22 of 34 (Man 13/17, Woman 9/17): starts with a seam over 4 mm rose from 3 to 11 (sleeve fronts 4.2–8.8 mm on 4 Man and 4 Woman starts, the belt's left side joint 10.0 mm, `collar-upper-attach` 5.9–7.6 mm), and the blazer's guard `blazer_front_hem_stays_unrolled_with_low_welt_strain_on_library_avatars` failed (`lapel-right-roll` 4.21 mm, 65.6 % peak strain on `lapel-right`). An interfacing that stiffens bending only (an interfaced fabric for those pieces, or a per-piece bending factor), with the starts brought closer to assembled, is the v0.2.9 candidate.

## v0.2.8 garment production A: darts and unfolding (`t3/v028-conf-pinzas-desdoblado`) — 12 December 2026

Fixes three pattern-production defects on `t3/v028-conf-pinzas-desdoblado` (from `b9f9be7`) without altering serialized formats, UI tools, or cloth simulation:

- **Internal diamond darts exported as internal markings instead of cutouts (`src/garment/markings.rs`, `src/garment/dxf_aama/template.rs`, `src/garment/print_pdf.rs`, `src/garment/export.rs`, `tests/diamond_dart.rs`):** added `markings::is_dart_hole`, `dart_hole_drill_points`, `contour_dart_drill_points`, and `panel_dart_drill_points` with documented `DART_DRILL_INSET_M = 0.015` (15 mm, clamped to 40 % of dart depth for darts shorter than 37.5 mm). In DXF-AAMA/ASTM, 1:1 PDF, and 1:1 SVG, a hole whose edges are all fully sewn to each other within the same piece is no longer emitted as a cutout (layer 11 / cutting contour); instead its stitching outline is written as a closed internal line (layer 8 / dashed internal line) and each apex receives a drill hole (layer 13 / 3 mm circle + crosshair) backed off into the dart intake. Unsewn cutouts and externally sewn holes remain cutouts. Simulation meshing and physics are unchanged.
- **Open contour dart allowance, mouth notches, and apex drill hole (`src/authoring.rs`, `src/garment/markings.rs`, `tests/sewn_edits.rs`):** `Command::DartCutSew` now copies the source boundary's seam allowance onto both dart legs (`leg_a`, `leg_b`) as well as the trailing segment (`after`), and adds matching 5 mm slit notches (`DART_MOUTH_NOTCH_LENGTH_M`) 2 mm from each mouth corner (`DART_MOUTH_NOTCH_OFFSET_M`) along `leg_a` and `leg_b`. Production exports derive one apex drill hole backed off 15 mm into the dart intake. In `tests/sewn_edits.rs`, `a_dart_on_a_sewn_boundary_shares_the_seam_either_side_of_its_mouth` previously asserted `assert_same_notches` (unchanged total notch count, encoding the missing mouth notches); it now keeps the exact `1e-12` position check for every pre-existing notch while asserting `old + 2` total notches and 10 mm allowances on `leg_a`, `leg_b`, and `after`.
- **Unfold clears on-the-fold metadata (`src/authoring/topology.rs`, `src/garment/print_pdf.rs`, `tests/unfold.rs`):** `unfold` now clears `piece.cutting.fold_edge = None` (preserving cut count, category, and notes, and restoring cleanly on undo), and `print_pdf::cutting_label` checks `panel.fold_line()` so neither unfolded pieces nor stale fold names print `"on the fold"` / `"al doblez"` or emit a DXF layer 6 mirror line.
- **Limitations:** `is_dart_hole` requires every edge of a hole to be fully covered by active seams internal to that hole; apex drill-hole derivation matches single-edge full-range self-seams joining adjacent edges at a shared apex; very narrow open contour darts whose seam allowance exceeds the 8× miter cap remain refused transactionally by `cutting_contour()`.

## v0.2.8 garment construction B: active-size 1:1 print, grading size removal, and box pleat consumption — 12 December 2026

Implemented on `t3/v028-conf-talla-graduado-pliegues` from `main` (`b9f9be7`):

- **1:1 print by active size and piece size labels (`src/garment/export.rs`, `src/garment/print_pdf.rs`, `src/atelier/animation_export.rs`, `tests/print_pdf.rs`, `tests/workshop_2d_v027.rs`, `docs/printing.md`):**
  - Added `PrintOptions::size: Option<String>` (default `None`) and shared `export::resolve_for_print`, which resolves graded templates through `grading::apply::template_in_sizes` using each group's active size (or its base size when no active size is set, or the explicit `PrintOptions::size` override).
  - Updated `print_layout` to compute exact polygon bounds from sampled outer contours, cutting contours, and notches so smaller graded sizes also print and label at their true dimensions rather than the base bounding box.
  - Added per-piece size labels (`Size <name>` / `Talla <name>`, and `Size <base> (base)` / `Talla <base> (base)` when printing the base size) to PDF piece labels, PDF cover subtitles, and 1:1 SVG piece labels, while keeping ungraded templates' labels unchanged.
  - `Atelier::print_options` sets `size: None` so `write_print_to` prints the active size(s) for both PDF and SVG without adding new UI controls.
- **Group-scoped `Grading::remove_size` and step-rule preservation (`src/garment/grading/mod.rs`, `tests/grading.rs`, `docs/grading.md`):**
  - Scoped `Grading::remove_size` strictly to panels belonging to the target group (so groups sharing `s1`, `s2`, … IDs never lose deltas) and spelled out stepped point/curve rules against the pre-removal group before deleting an interior size so outer sizes keep their exact geometry.
  - Kept `self.graphics` intact in `remove_size` whenever another group still defines the removed size ID, and updated `Grading::sanitize` to prune panel and graphic size entries against each panel's own group rather than the global union of all groups.
- **Box and inverted box pleat `4d` consumption (Issue #65; `src/garment/pleats.rs`, `src/atelier/pleats_ui.rs`, `src/atelier/i18n.rs`, `scripts/zh_cn/zh/b12.tsv`, `src/atelier/chinese.rs`, `tests/pleats.rs`):**
  - Updated `PleatKind::Box` and `PleatKind::InvertedBox` crease positions from `c ± 0.5d, c ± 1.5d` (3d consumption, non-flat) to `c ± d, c ± 2d` with tack `[c - 2d, c + 2d]` (spacings `(d, 2d, d)` with central span `2d = 2 ×` lateral span and `4d` total fabric consumption). Left `PleatKind::Knife` and all fold angles (`330°` / `30°`) untouched.
  - Corrected the reversed orientation comments on `OUTER_FOLD_DEGREES` / `INNER_FOLD_DEGREES` to match the project winding convention (front face opposite the solver normal) and updated the Depth hover tooltip in `pleats_ui.rs` (plus Spanish and Simplified Chinese translations) to state `2×` depth for knife pleats and `4×` depth for box / inverted box pleats.
  - Updated two existing tests that depended on the old `3d` box-pleat spacing: `garment::pleats::tests::box_pleats_mirror_and_inverted_ones_fold_the_other_way` (`0.045` → `0.06` for `d = 0.015`, which previously asserted the buggy `3d` tack span) and `tests/pleats.rs::pleats_add_grouped_folded_lines_and_tacks_in_one_edit` (second-set box pleat depth `0.01` → `0.015`, because under the corrected `4d` spacing `0.30 ± 0.01` lands directly on top of the first set's knife-pleat creases at `0.29` and `0.31`).
- **Verification (12 December 2026):** Passed `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3675 / 3675` entries, `0` fallbacks), `cargo clippy --locked --no-default-features --all-targets -j 2 -- -D warnings`, `cargo clippy --locked --all-targets -j 2 -- -D warnings`, and the full CPU test suite `cargo test --locked -j 2 -- --test-threads=2` (`216` test suites, `2192` passed, `0` failed, `31` ignored; no GPU used).
- **Limits:** 1:1 printing outputs one active (or requested) size per group rather than a nested multi-size sheet; `Grading::remove_size` without `sanitize` keeps graphic rules for a removed size ID if another group shares that ID; saved projects keep their already-computed pleat lines.

## v0.2.7 Round-4 UI/render release polish & experimental tailoring status — 8 December 2026

Follow-up release polish on `feature/v0.2.7-unified` (from `f4fe1b6`) fixing the UI/render findings from Round-4 live visual QA while marking tailored coats experimental in `0.2.7`:

- **Watertight outward-wound `ThickFace` bevel rim (`src/render.rs`):** extracted `emit_thick_rims` keeping directed boundary edges `(u, v)` paired with smooth per-vertex outward normals averaged across curves and 90° corners (`vertex_outward`), sharing bit-identical `top`/`mid`/`bot` edge vertices and consistent outward triangle winding so bevel segments no longer alternate light/dark (`front_facing` sign flip) or tear open at belt ends (`comfort_tests::thick_rim_is_watertight_and_uniformly_outward_wound`).
- **All-angle tight camera framing & synchronous `view.frame` (`src/atelier/view_controls.rs`, `src/atelier/camera_views.rs`, `src/atelier/agent_base_tools.rs`):** extracted `frame_points_in_view` and `Atelier::framing_points` projecting actual garment vertices onto camera `(right, up, to_eye)` axes with `TIGHT_FRAME_MARGIN = 1.16` and iterative perspective NDC centering; removed the hardcoded `1280×960` aspect override for `screenshot: true` in `agent_camera` so portrait viewports frame tightly in back/top/3-4/isometric views without clipping (`tight_all_angle_framing_keeps_portrait_garment_centered_without_clipping`); updated `frame_selection_or_all` (`view.frame`) to prefer selection -> garment -> mannequin and apply framing synchronously so `camera` immediately reports the updated distance and target.
- **2D badge hysteresis, interior hover, chain-seam chip coalescing & guide obstacle avoidance (`src/atelier/board.rs`):** added per-panel `Board::badge_zoom_latch` with `195.0 / 310.0 px` Schmitt-trigger hysteresis (`update_badge_zoom_latch`), cleared on `fit_corners`; enabled interior piece hover (`can_hover_piece`) across all selection/manipulation tools (including default `Tool::Grab`); coalesced contiguous chain-seam runs per `(seam, side, panel)` via `push_coalesced_chip`; and separated colliding chips and body-level guide label rects (`paint_body_levels` -> `paint_pills_and_chips`) so `BUSTO`/`CINTURA`/`CADERA` labels stay unobstructed.
- **Complete ES/ZH seam & boundary localization (`src/atelier/i18n.rs`, `src/atelier/chinese.rs`, `scripts/zh_cn/zh/r3_v027.tsv`, `seams_ui.rs`, `sewing_ui.rs`, `garment_display.rs`, `seam_links.rs`, `seam_walk.rs`, `board.rs`):** added `i18n::boundary_display_name` covering standard template boundaries, structural seam edges, and numeric/`-lN`/`-rN`/`-a`/`-b` suffixes (`131` `boundary:*` ES/ZH keys + `3` seam-length check `STATUS_TEMPLATES`), prevented double `"Costura Costura 1"` / `"缝线 缝线 1"` inspector headers, widened `SeamColumns` (`JOINS_FROM = 360`, `0.56` name split), and localized inspector Side A/B, row tooltips, 3D selection & stitch-link chips, 2D selected/hover/insert boundary pills, sewing confirmation cards, sewing audit (`Revisión de costuras`), `Check sewing length` status, and `Walk seam` HUD.
- **Experimental tailoring status (`docs/garment-spec.md`, `docs/handoff.md`):** documented `blazer`, `trench`, and `peacoat` (`collar: lapel` with `single_breasted` / `double_breasted`) as **experimental** in `v0.2.7` without altering `outerwear.rs` physics (scheduled for multi-stage collar/front settling in `v0.2.8`).
- **Silent offline automatic startup update checks (`src/atelier/update_ui.rs`, `docs/updates.md`):** removed the `FashionCraft:` `stderr` error log on offline automatic startup update checks so `--net=none` AppImage verification (`scripts/check-appimage.sh`) stays clean while manual `Help > Check for updates...` continues to surface errors in the update window.
- **Set-in sleeve cap rise helper & morphology check alignment (`src/garment_spec.rs`, `tests/garment_spec_p1_polo_morphology.rs`):** extracted `Body::sleeve_cap_rise` for the acromion shoulder-seam allowance added in `cf05d92` and aligned the `a_muscular_mans_long_sleeved_polo_is_built_whole` rest-length expectation (`arm + body.sleeve_cap_rise() - WRIST_GAP`).
- **Verification (8 December 2026):** Passed `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3675 / 3675` entries, `0` fallbacks), `cargo clippy -D warnings` (`--no-default-features` and `--features desktop`), `225/225` in `--no-default-features --lib`, `1131` passed (`4` ignored) in `--features desktop --bins --lib` (`272` lib, `426` `cloth-fit`, `431` `fashioncraft`, `2` `fashioncraft-cli`), `26/26` in `--no-default-features` garment suites (`garment_spec_tailoring` `11/11`, `garment_spec_v3` `13/13`, `wrist_sleeves` `2/2`), and `68/68` across `10` `--features desktop` integration suites (`agent` `10`, `appearance` `6`, `authoring` `12`, `board_locks` `4`, `command_registry` `7`, `faces` `2`, `seam_zipper` `6`, `trim_look` `2`, `trim_model` `9`, `workshop_2d_v027` `8`).

## v0.2.7 Round-3 live visual QA hardening — 8 December 2026

Follow-up fixes on `feature/v0.2.7-unified` (from `4a20b58`) resolving the remaining visual, tailoring, seam-ramp, camera framing, 2D overview badge, and ES/ZH localization findings:

- **Tailored collar wing drop, waist ease, and bit-exact double-breasted isolation (`src/garment_spec/outerwear.rs`, `src/garment_spec.rs`, `docs/garment-spec.md`, `tests/garment_spec_tailoring.rs`):** added per-style crescent parameters (`notched` single-breasted: `30°` half-angle, cosine-tapered stand `2.6 -> 1.7 cm`, fall `4.5 -> 4.9 cm`, `notch_cut = 2.9 cm`, `tailored_collar_ring_notched` with `taper_per_m = 1.5`, hip widening when `body.hip > body.bust`, and snug `sleeve-*-front/back` seams; `peaked` single-breasted: `26°`, tapered stand `2.8 -> 2.4 cm`, `4.5 cm` fall, `notch_cut = 3.2 cm`, `taper_per_m = 1.4`; `double-breasted`: isolated `lapel_collar_double` and `tailored_collar_ring` at `26°`, uniform `2.8 cm` stand, `4.5 cm` fall, `notch_cut = 3.0 cm`, `taper_per_m = 1.4`), and defaulted tailored coats to `render_thickness_mm` (`1.8–2.8 mm`) with a `[232, 235, 240]` slate fallback.
- **Seam stiffness synchronization & selective ramp mask (`src/vbd.rs`, `src/garment/sdf_arrange.rs`, `src/atelier/agent_tools.rs`, `src/agent_headless.rs`):** updated `VbdSolver::set_garment` to synchronize internal `self.stitches` stiffnesses alongside `self.garment.seams`; added `open_seam_mask` / `scale_masked_garment_seams` so pre-layered tailored lapel coats (`lapel-*-roll`) settle cleanly at `1.00×` from `t = 0` in live GUI, headless MCP, and 25 s GPU tests while other unwrapped coats keep `tack:*` and `*-roll` seams unmasked during the `0.25 -> 0.60 -> 1.00` ramp.
- **3D lapel bevel rim, button seating, and occluded polygon performance (`src/render.rs`, `src/garment/trims.rs`, `src/atelier/edges_3d.rs`, `tests/trim_look.rs`):** replaced `ThickFace` rim triangles with a watertight 2-quad crowned bevel edge (`rim_shade = rim_color * 0.58`) so folded lapels read head-on in neutral fabrics; restricted button projection strictly forward (`(hp - p).dot(n) > 0.0002`), sampled crown height over 16 dual-ring points (`0.55 r`, `1.05 r`), added 3D cylinder rim + back disc geometry, and shrank fastened buttonhole thread spans to the central `22%`; cached panel AABBs via `OnceCell` and filtered occluded `edges_3d` outlines against `shown_ids`.
- **2D overview badge decluttering, tight MCP camera framing, and ES/ZH seam localization (`src/atelier/board.rs`, `src/atelier/agent_base_tools.rs`, `src/atelier/seams_ui.rs`, `src/atelier/selection_context.rs`, `src/atelier/i18n.rs`, `src/atelier/chinese.rs`, `scripts/zh_cn/zh/r3_v027.tsv`):** raised `ZOOMED_OUT_BADGE_MIN_PX = 195.0` / `ZOOMED_OUT_BADGE_MAX_PX = 310.0` to hide zoomed-out seam number badges over overview guide labels; projected all 8 bounds corners in `camera` `frame: true` with `1.10×` margin at screenshot aspect `1280×960` along `front_z`; and localized inspector seam names and selection context summaries (`73` ES/ZH seam keys, `3541/3541` strict-complete).
- **Verification (8 December 2026):** Passed `6/6` opt-in `--release` 25-second `GpuVbd` (`f32`) cases (`gpu_vbd_25s`: `blazer-notched` `3.13 / 3.01 mm`, `2.51 / 1.67 kPa`; `blazer-peaked` `2.65 / 3.13 mm`, `2.20 / 6.86 kPa`; `trench` `2.69 / 3.69 mm`, `4.33 / 11.74 kPa`; `0.00% over30` and level hems across all 6, surviving `simulation.reset`), plus sequential CPU suites: `225/225` in `--no-default-features --lib`, `1128/1128` passed (`4` ignored) in `--features desktop --bins --lib`, `26/26` in `--no-default-features` garment integration (`garment_spec_tailoring` `11/11`, `garment_spec_v3` `13/13`, `wrist_sleeves` `2/2`), and `93/93` across 16 `--features desktop` integration suites (`agent`, `agent_trims_props`, `appearance`, `authoring`, `board_locks`, `command_registry`, `faces`, `fray`, `object_trim`, `p1_sdf_arrange_and_comfort`, `piping`, `seam_zipper`, `shapes2d`, `trim_look`, `trim_model`, `workshop_2d_v027`).

## v0.2.7 Round-2 live visual QA hardening — 8 December 2026

Follow-up tailoring, 3D rendering, drape-preservation, camera framing, and ES/ZH localization fixes on `feature/v0.2.7-unified`:

- **Tailored coat architecture & OGC stability (`src/garment_spec/outerwear.rs`, `src/garment_spec.rs`, `docs/garment-spec.md`, `tests/garment_spec_tailoring.rs`):** replaced the two-piece collar seam with a one-piece curved crescent `collar-upper` (`2.8 cm` stand + `4.5 cm` fall, `layer = 3`, `12 mm` mesh) driven by an internal 7-point `"roll-line"` `LineFold` (`330°`, inset `1.0 cm`, linear `0.00018 / bend_warp` stiffness `18.0` wool / `90.0` cotton) on an outward-flaring conical ring (`taper_per_m = 1.4`, `COLLAR_CLEAR = 15 mm`); opened a crisp V-notch ledge (`lapel-notch-*`, `q_collar = 0.54`, `7.4 cm` single-breasted peaked width); added bust-projection and `bend_warp` normalization for `lapel-*-roll` (`3.27` flat wool / `5.06` notched contoured wool / `8.0` peaked wool & cotton); increased notched single-breasted front extension to `3.5 cm` with `6` vertex-exact button-bar tacks (`4` on `2.0 cm` peaked fronts); and raised tailored side seams to `4×` shoulder stiffness.
- **Proud fastened buttons & 3D internal polygon display (`src/garment/trims.rs`, `src/atelier/edges_3d.rs`, `src/garment/sdf_arrange.rs`, `src/atelier/authoring_ui.rs`, `src/agent_headless.rs`, `tests/shapes2d.rs`):** projected fastened lower-layer buttons onto the overlying buttonhole panel face with crown + thread-clearance lift so button discs render proud of outer layers; occluded passive 3D internal outlines against the avatar and visible panels (`edges_3d.rs`) while applying tight-clearance `ArrangeOptions::for_draped_edit` (`preserve_drape: true`) during draped `InternalPolygon` edits so shapes stay flat against the draped surface without crossed spikes.
- **Simulation reset & 2D/3D workspace polish (`src/atelier.rs`, `src/atelier/agent_tools.rs`, `src/atelier/agent_base_tools.rs`, `src/atelier/workspace.rs`, `src/atelier/chrome.rs`, `src/atelier/pin_tool.rs`, `src/atelier/board.rs`, `src/atelier/view_controls.rs`, `src/atelier/camera_views.rs`):** cleared `simulation_error`, `agent.blocker`, and rest state on `ResetSimulation` (and allowed reset preflight even when a blocker is active); fixed `workspace::slim` slider scoping and wrapping inside `horizontal_wrapped`, constrained `floating_capsule` content width, and set `slider_width = 56.0` in `chrome.rs` so floating 3D HUD sliders wrap cleanly without clipping; wrapped 2D panel watermarks at whole-word boundaries (`piece_label_galley`) and decluttered zoomed-out overview badges (`ZOOMED_OUT_BADGE_MIN_PX` / `ZOOMED_OUT_BADGE_MAX_PX`); updated `frame_selection_or_all` (`view.frame`) to frame both 3D and 2D (`frame_board_action`); and focused MCP `camera` (`frame: true`) onto `ViewBounds::garment` first.
- **ES/ZH localization & fabric label wrapping (`src/atelier/i18n.rs`, `src/atelier/chinese.rs`, `src/atelier/chrome.rs`, `src/atelier/authoring_ui.rs`, `scripts/zh_cn/zh/r3_v027.tsv`):** localized the `SIMULATION PAUSED` OGC blocker/error strings (including piece-list suffixes in `status()`) and normalized `collar-upper` / `collar-under` piece keys in `i18n::piece_display_name`; preserved `(approx.)` / `(aprox.)` / `（约）` when formatting `i18n::fabric_display_name` for isolated piece fabrics; and changed the inspector `Fabric` button from `.truncate()` to `.wrap()`.
- **Tailoring verification:** Passed `10/10` CPU tests in `garment_spec_tailoring` (Man & Woman `blazer` `peak_p95 = 2.56 / 1.34 kPa`, `trench` `3.75 / 10.05 kPa`, `0.00–0.09 %` over `30 %` strain, max seam gaps `2.56–3.18 mm`) and `6/6` opt-in 25-second `GpuVbd` (`f32`) cases (`gpu_vbd_25s`: `blazer-notched` `1.86 / 2.23 kPa`, `blazer-peaked` `1.21 / 10.42 kPa`, `trench` `4.33 / 11.74 kPa`, `0.00 %` over `30 %`, max seam gaps `2.59–3.69 mm`, level hems, clean post-reset GPU re-step).
- **Verification:** Passed `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3468 / 3468` Spanish and Chinese entries, `0` falling back to English), `cargo clippy -D warnings` (`--no-default-features` and `--features desktop`), CPU unit suites (`-j 2 -- --test-threads=2`: `223` `--no-default-features --lib`, `1126` `--features desktop --bins --lib` [`269` lib + `425` `cloth-fit` + `430` `fashioncraft` + `2` `fashioncraft-cli`, `4` ignored]), `86` desktop integration tests across 10 suites (`shapes2d` [`13`], `trim_look` [`2`], `p1_sdf_arrange_and_comfort` [`5`], `drafting_tools` [`13`], `appearance` [`6`], `authoring` [`12`], `agent` [`10`], `board_locks` [`4`], `cutting_data` [`6`], `grading` [`15`]), `25` `--no-default-features` garment integration tests (`garment_spec_v3` [`13`], `wrist_sleeves` [`2`], `garment_spec_tailoring` [`10`]), and `cloth-template validate` across all 6 `examples/templates/*.json` files.

## v0.2.7 QA hardening (Wave 1 + Wave 2) — 8 December 2026

Follow-up QA fixes on `feature/v0.2.7-unified` (from `e5726f3`) addressing desktop modal safety, 2D/3D workspace ergonomics, drape retention, tailoring stability, and ES/ZH localization:

- **Non-blocking native file & message dialogs & Home dirty-document confirmation (`src/atelier/file_dialog.rs`, `documents_ui.rs`, `home.rs`, UI dialogs):** migrated native `rfd` file/message dialogs off synchronous AppKit modal loops onto main-thread polled `AsyncFileDialog` / `AsyncMessageDialog` futures backed by an `egui::Context` waker, and wired `Home` preset and recent-project actions through `confirm_replace_document` so Save/Discard continues opening without a second click.
- **2D drape retention & editing (`src/authoring.rs`, `src/atelier/authoring_ui.rs`, `tests/shapes2d.rs`):** planar 2D UV drape transfer and OGC micro-separation fallback before flattening on `EditorTransition::install` preserve active 3D drapes across internal polygon/cut edits and record pre-edit snapshots for rollback.
- **3D HUD & Grab bar ergonomics (`src/atelier/workspace.rs`, `pin_tool.rs`, `chrome.rs`):** clamped `floating_capsule` width to `(pane.width() - 20.0).max(160.0)` and constrained it to the pane so `"garment-capsule"` never overflows across the 3D/2D split; compacted `pin_tool_bar` in Grab sub-mode to the mode strip + pin/tack counts while scoping Pin management actions to Pin mode and Tack/Button fastening actions to Tack mode.
- **2D pattern board UX (`src/atelier/board.rs`, `view_controls.rs`):** made the 2D header `[ ]` Frame button selection-aware (framing selected piece(s) and internal shapes, toggling back to `fit_board` when already framed closely); mapped physical mouse wheel steps (`MouseWheelUnit::Line`) to cursor-anchored zoom in `NavigationMode::Trackpad` while preserving two-finger `Point` scroll pan and pinch/`Cmd+scroll` zoom; suppressed non-emphasized seam chips and edge/panel dimension labels on zoomed-out panels (`max(w, h) < 110 px`) unless hovered or in `Tool::Sew`/`Tool::WalkSeam`.
- **ES/ZH localization & concise fabric labels (`src/atelier/i18n.rs`, `scripts/zh_cn/zh/r3_v027.tsv`, `src/atelier/chinese.rs`, `object_browser_ui.rs`, `authoring_ui.rs`, `fabrics_ui.rs`, `board.rs`, `chrome.rs`, `agent_hub.rs`):** added `i18n::fabric_display_name` (localizing `(approx.)` and putting localized piece names first for isolated fabric clones as `"{piece} · {preset}"` while keeping persisted `Fabric.name` untouched), `i18n::piece_display_name` (translating standard default piece names and numeric/copy variants at display time while keeping custom renames verbatim), and ES/ZH translations for `"AI agent ({}): {}"`, `"AI agents could not start: {}"`, and MCP agent tool names (including `"screenshot"`).
- **Tailoring refinement (`src/garment_spec.rs`, `src/garment_spec/outerwear.rs`, `docs/garment-spec.md`, `tests/garment_spec_tailoring.rs`):** two-piece pre-turned tailored collar (`collar-stand` + flared conical `collar-upper`), 2-vertex GPU-exact button and belt-loop bars (`terms.len() <= 4`), `0.17` double-breasted torso ease, and multi-row 2D pattern board layout; verified `25/25` across `garment_spec_tailoring` (`10`), `garment_spec_v3` (`13`), and `wrist_sleeves` (`2`).
- **Verification:** Passed `cargo fmt --all -- --check`, `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3458 / 3458` Spanish and Chinese entries, `0` falling back to English, `chinese::tests::every_character_is_in_the_fonts` ok), `cargo clippy -D warnings` (`--features desktop` and `--no-default-features`), and CPU test suites (`-j 2 -- --test-threads=2`: `222` `--no-default-features --lib`, `1125` `--features desktop --bins --lib` [`268` lib + `425` `cloth-fit` + `430` `fashioncraft` + `2` `fashioncraft-cli`, `4` ignored], and `78` desktop integration tests across `shapes2d` [`12`], `drafting_tools` [`13`], `appearance` [`6`], `authoring` [`12`], `agent` [`10`], `board_locks` [`4`], `cutting_data` [`6`], and `grading` [`15`]).

## v0.2.7 community polish pack and tailoring stabilization — 7 December 2026

Follow-up integration on `feature/v0.2.7-unified` (from `cf05d92`) combining community usability fixes, first-run OS locale detection, and tailored outerwear stabilization:

- **2D authoring & workspace community fixes:**
  - `#45` — internal polygon closing and double-click finish on the 2D pattern board.
  - `#43` — per-piece shared fabric appearance isolation (cloning the shared fabric entry for selected pieces without resetting the active 3D drape).
  - `#47` — piece renaming in place without resetting the active drape or physics state.
- **First-run OS locale default (`PR #40`, contributed by `yuCheng-ai` / `sxding`, review-hardened):**
  - When no `preferences.json` exists yet (`ErrorKind::NotFound`) and no smoke/drag/perf/authoring test, scripted demo (`demo::window_size()`), or Assistant evaluation (`FASHIONCRAFT_ASSISTANT_EVAL`) is running, `settings::load_for_startup` infers the initial UI language from the host OS locale via `Language::system_default(workspace::has_chinese_font())` with zero new crate dependencies; `Preferences::default()` and saved preferences remain unchanged.
  - **POSIX / macOS precedence:** `LC_ALL` / `LC_MESSAGES` `C`/`POSIX`/`C.*` force `English` and ignore `LANGUAGE`; non-C `LC_ALL` takes priority (with `LANGUAGE` fallback), otherwise colon-separated `LANGUAGE` precedes `LC_MESSAGES`; on macOS, `CFLocaleCopyPreferredLanguages` (`CoreFoundation`, 128-byte UTF-8 buffer with RAII `CFRelease` guard) precedes shell `LANG` while staying overridden by `LC_ALL`/`LANGUAGE`/`LC_MESSAGES`.
  - **Windows & Chinese script policy:** `GetUserDefaultUILanguage` inspects both primary and sublanguage IDs so only Simplified Chinese (`zh`, `zh-CN`, `zh-SG`, `zh-Hans`, Windows sublangs `0x00`/`0x02`/`0x04`) selects `Language::Chinese` (and only when `NotoSansSC-Regular.otf` is present on disk); Traditional Chinese (`zh-Hant`/`zh-TW`/`zh-HK`/`zh-MO`) and unsupported display languages (`und`) fall back to the next preferred language or `English` instead of adopting the regional format locale; `GetUserDefaultLocaleName` runs only when `ui_lang == 0` with explicit slice bounds checking.
- **Minor i18n polish:** localized quick-export status (`Export: {}`), added singular 1-page Spanish status template (`Patterns at 1:1 saved: 1 pages in {}`), and added Spanish entries for notch-boundary and rotate-mode status messages.
- **Tailoring stabilization:** stabilized `blazer` front hem, welt pocket, and lapel drape and refined `Man · medium` `trench` fit.
- **Verification:** Passed `cargo fmt --check`, `clippy -D warnings` (`--features desktop` and `--no-default-features`), strict i18n check (`3367 / 3367` Spanish and Chinese entries, `0` fallback), and CPU test suites (`-j 2`, `--test-threads=2`: `222` `--no-default-features` lib tests, `905` desktop bin/lib tests, and `100` integration and tailoring physics tests).

## v0.2.7 unified integration (`feature/v0.2.7-unified`) — 3 December 2026

From `c887aff`, merging in order `85ed854` (updater, fast-forward), `63461ec` (2D workshop),
`56fd325` (rigged export core), `68f64d1` (headless MCP CLI and photo bench, with the tailoring
branch `e3746b2`) and `873d1af` (avatar hair). Conflicts were `src/bin/fashioncraft-cli.rs` (the
headless front's `Cli` parser keeps `mcp [--headless]` and `photo-bench`, and gains
`Cli::Update`, which hands its options to the updater's `update`) and this file (every entry
kept).

- **2D workshop (`63461ec`):** `CornerTreatment` on each boundary start of the cutting contour
  (`Command::SetCornerTreatment`, directional pairs swapped by mirror and unfold), grain lines with
  double arrowheads in the 1:1 PDF and print SVG, and the read-only **Walk seam** tool
  (`authoring::seam_walk`, `atelier/seam_walk.rs`) with matched notch pairs
  (`Command::SetNotchPair`). See [markings](markings.md#corner-treatments).
- **Rigged export core (`56fd325`):** skin-weight transfer onto the garment and skinned glTF/FBX
  under the bind-pose contract; see [interoperability](interoperability.md#rigged-gltf-20-and-binary-fbx-74-export).
- **Export options (this integration):** `GltfOptions::skin_surface` / `FbxOptions::skin_surface`
  name the bare body the garment's weights come from (else `scene.avatar`). File › Export ›
  glTF / FBX open option windows (`GltfDialog`, `FbxDialog` in `atelier/animation_export.rs`):
  retopology, weld, quads (FBX), rigged and include-avatar; a rigged export loads the rest avatar,
  builds its rig from the project pose and poses rig and body as the export's first frame (the
  animation at 0 s with a take). `export_gltf_to` / `export_fbx_to` delegate to `write_gltf` /
  `write_fbx`, which take the project, scene and take, so desktop unit tests exercise them without
  a window or GPU (posed fitting, weld, with and without the avatar, a take, avatar removed).
  `tests/rigged_export.rs` checks that `avatar: None` + `skin_surface` gives the same garment
  weights as `avatar: Some(body)`.
- **Polish:** `SetNotchPair` adds only the side that lacks the notch and refuses a pair present on
  both sides; the end-corner selector names `MirroredHem` / `Squared90` with "(next)"; the
  trench test's button fastening tacks must close to `to < 0.75 · from` (was 0.67); the seam-walk note is translated.
- **Localization:** Spanish for every new v0.2.7 string; `scripts/zh_cn/zh/r3_v027.tsv` brings
  the Chinese table to 2904 / 2904 entries (`check --strict-complete` exits 0), including the
  176 entries `c887aff` still showed in English. The timeline's `+ Key ▾` and `Take ▾` menus
  lose the `▾`, which no workspace font draws (`chinese::tests::every_character_is_in_the_fonts`). Version `0.2.7` in `Cargo.toml`, `Cargo.lock` and
  the README download links.
- **Usability polish (Discord & backlog #26 / #28 / #32):** Property Editor `X / Y / Z` transform
  fields read and write the piece bounding-box centre matching the 3D gizmo (`placement_from_center`);
  activating a modal 3D tool clears competing ones and yields `Tool::Place` / `Tool::Grab` / `Tool::Inspect`
  controls and highlights (re-selecting `Tool::Place` exits the modal tool); the 2D avatar silhouette
  stays fixed at the board origin (`silhouette_uv`, `silhouette_levels`) and panning, zooming, or
  closing the first drawn panel marks `board.fitted = true` so the piece does not jump; the empty-board
  `"Start a pattern"` card dismisses via `×` or when picking drawing/shape tools; and every command in
  `TOOLS_2D` / `TOOLS_3D` carries a translated hover tooltip (`command_tooltip_help`).
- **Limits:** the export windows were not opened in a live window here; the GPU smoke and visual
  checks of the hair fix remain pending as their fronts recorded. The rigged export binds one pose;
  skeletal keyframes are still not exported with takes.

## Release manifest and in-place updater — 3 December 2026

Implemented on `t3/updater-v027` from `main` (`c887aff`), see [`docs/updates.md`](updates.md).

- **Core module ([`src/update.rs`](../src/update.rs)):** FIPS 180-4 streaming `Sha256`, SemVer 2.0 comparison, `UpdateManifest` parsing and URL validation (`https://`, `file://`, loopback `http://` for local/CI tests only), 24-hour `<session>/update-cache.json` + `If-None-Match` `ETag` cache, `download_verified` (`<name>.part` + size cap + SHA-256 before moving files), install kind detection (`artcraft_launcher`, `macos_app_bundle`, `windows_msi`, `windows_portable_zip`, `linux_appimage`, `manual`), atomic AppImage and macOS `.app` replacement with 3 s launch-watch `.prev` rollback (fail-closed `codesign` `TeamIdentifier` check when signed), Windows MSI/portable PowerShell helpers (escaping ASCII `'` and U+2018/2019/201A/201B), and Zip-slip-guarded `.zip` extraction.
- **Desktop UI ([`src/atelier/update_ui.rs`](../src/atelier/update_ui.rs), [`src/atelier/settings.rs`](../src/atelier/settings.rs), `commands.rs`, `menus.rs`, `i18n.rs`, `scripts/zh_cn/zh/r2_settings.tsv`):** `Help › Check for updates…` (`CheckForUpdates`, command registry count `230`), background first-frame check respecting `Preferences › Updates`, demo/eval/preview suppression, two-stage download -> UI-thread `document.dirty` re-check -> install, Spanish and Simplified Chinese translations.
- **CLI & CI ([`src/bin/fashioncraft-cli.rs`](../src/bin/fashioncraft-cli.rs), [`.github/workflows/fashioncraft-release.yml`](../.github/workflows/fashioncraft-release.yml)):** `fashioncraft-cli update --check|--install [--json] [--url URL]` (`--install` handles writable Linux AppImages without relaunch); release workflow generates `update.json` beside `SHA256SUMS.txt` and runs `update-roundtrip` in an isolated loopback network namespace.
- **Limitations:** SHA-256 over HTTPS checks transport/manifest integrity rather than an asymmetric detached signature; macOS `.dmg` mount and Windows helpers run OS-specific tools and are unit-tested on all platforms via helper/plist/script/zip tests and mocked fetchers rather than live Windows/macOS installer launches here.

## Headless MCP CLI and the photo bench runner (`t3/headless-photo-bench-v027`) — 3 December 2026

Front 5 of v0.2.7, on `c887aff` with the tailoring branch (`e3746b2`: trench, blazer, peacoat
with lapels, overlap and belt) merged.

- **`fashioncraft-cli mcp --headless`** (`src/agent_headless.rs`): `HeadlessSession` implements
  `agent::AppLink` over a `FittingProject`, its `FittingScene` and an `authoring::History`, with
  no egui, eframe or wgpu (it builds with `--no-default-features`). Edits go through
  `authoring::apply` and the history as the window's editor installs them (drape kept where it
  starts clear, otherwise the flat arrangement); changes that leave cloth inside cloth or the body
  are separated (`sdf_arrange::separate_for_ogc`) or undone, as in the window. `garment_spec` and
  `simulate` drape on the CPU (VBD + OGC) for simulated seconds, with the window's transient seam
  stiffness ramp (0.25 → 0.60 → 1.00 when a seam is open wider than 5 cm); the solver gets the
  scaled garment, the scene's compiled garment keeps 1.00, and the rest check waits for the last
  stage. Pictures come from a software rasterizer (`agent_headless/raster.rs`). Window-only tools
  (`render`, `render_settings`, `grab`, `style_line`, `trace_on_body`, `place_graphic`,
  `attach_prop_3d`) answer with an explicit error. See [agents](agents.md#mcp-claude-desktop-claude-code-cursor-artcraft).
- **Photo bench runner** (`src/photo_bench.rs`, `fashioncraft-cli photo-bench`): per-field
  NGL-style scoring of the last `garment_spec` call, omitted fields read as `garment_spec`'s
  effective value for the kind (style fill-ins from `resolve_style`, then the kind's defaults),
  `slit.position`, `style_cuts.count_min`, soft fabric and colour apart, `must_mention` groups,
  and the simulation health of what was built headless. Three modes: `--verify-cases`
  (offline), `--transcripts <dir>` (offline) and live (`--provider`, or `FASHIONCRAFT_ASSISTANT_EVAL`;
  HTTP providers, desktop build). The model is sent the picture and `request` only.
- **Cases:** `pb11-polo` and `pb12-trench` are in scope now (renamed with their photos,
  `must_mention` removed, labels for polo and tailored-trench fields). `agent_eval::Case` has
  `attachments` (default empty; the window's evaluation attaches them).
- **Tool description:** `garment_spec`'s description no longer says lapels, shirt collars, welt
  pockets and button fronts are unbuilt (the polo and tailoring branches build them); it names
  `polo`, `shirt`, `trench`, `blazer` and `peacoat`, and keeps two-piece sleeves as unbuilt.
- **Checks:** `tests/headless_cli_and_photo_bench.rs` (MCP JSON-RPC on a session, the CLI as a
  subprocess for `mcp --headless` and `photo-bench --verify-cases`, the scorer, all twelve cases
  built and scored on the CPU).
- **Limits:** headless `seconds` are simulated, not wall-clock; CPU drapes in a debug build are
  slow (about 0.8 s per 1/60 s step), so run the bench in release. The verify test builds the
  twelve cases without draping (the drape is tested on one garment). Headless pictures are
  schematic (orthographic, flat-shaded, no textures). Avatars made headless carry their shape,
  not their skin or hair; poses apply at once instead of gradually. Only the commands that need
  no window run in `command_run`. The colour score is a heuristic (CIE76 ΔE ≤ 35 to a few
  reference colours per name). No live model run was made for this change.

## Avatar hair and cut-out rendering — 3 December 2026

Hair, eyebrows and eyelashes showed one-pixel holes, dark fringes and thinning at a distance on a
1× Linux Vulkan display (`src/cloth.wgsl`, `src/render.rs`, `src/render/fabric_maps.rs`,
`src/render/graphics.rs`; [fabric maps](fabric-maps-and-photoreal-render.md)). The opaque
viewport pipeline now uses alpha to coverage when multisampled, with a pixel-wide coverage ramp
and colour-only writes; single-sample and Translucent drawing keep the exact 0.4 and 0.5
cut-offs through the shader's `ALPHA_TO_COVERAGE` override. Avatar cut-out images are
`LayerKind::Cutout` layers, resized in premultiplied alpha, with alpha-weighted colour bleeding
and coverage-preserving mipmaps; cut-out parts are lifted 0.8 mm toward the camera against depth
fighting with the skin (cloth less than 0.8 mm in front of hair, such as a tight hood, can let
it show through). Unit tests cover the bleeding, the premultiplied resize of a 2304 px cut-out,
the alpha-weighted mips, the coverage of the bundled `bob02`, `ponytail01` and `short02` hair
across mip levels 1–5, and shader validation with both override values. Visual confirmation on
a 1× Vulkan display and under Direct3D 12 is pending.

## Simplified Chinese interface — 3 December 2026

`Language::Chinese` (`"chinese"` in `preferences.json`, also read as `"中文"`, `"简体中文"`,
`"汉语"`) joins English and Spanish in the Language menu and in Preferences. Contributed by yockii
in PR #23 on 0.2.5 and rebased onto v0.2.6 (`11f70b0`).

- **Text:** `atelier/chinese.rs` is generated by `scripts/zh_cn/fc_i18n_tools.py generate` from
  `scripts/zh_cn/zh/*.tsv`. Each line is `key|status|extra<TAB>English<TAB>Chinese`, matched
  by the exact English text, never by a position in a Spanish table: `key` for the Spanish tables
  (`i18n::spanish`, `i18n::ux_spanish`, `grading_ui`, `home`), `status` for
  `i18n::STATUS_TEMPLATES`, `extra` for text those tables lack. The conversion from PR #23's
  positional lines kept every translation: the regenerated table has the same 3,056 words, 51
  status templates and 148 message templates; the four words two tables named differently
  (`Clear`, `Place`, `Step`, `Size`) keep the one PR #23 showed, the other as a comment.
- **Coverage:** `fc_i18n_tools.py check . scripts/zh_cn/zh` validates the lines (placeholders,
  control characters, double spaces, half-width punctuation beside Chinese, duplicate keys) and
  prints the coverage; text added in v0.2.6 (the body comfort view, the avatar maker's
  measurements, the dock and the like) falls back to English. `fc_i18n_tools.py missing` lists
  it as TSV lines ready to translate; `check --strict-complete` fails while any remain.
- **Language at hand:** `settings::apply` stores the language in the egui context
  (`i18n::ui_language`) and shows it on the thread (`Language::show`), so `i18n::tr`,
  `i18n::tr_ui` and `i18n::trf!` agree. Status messages stay English in the code, as the agents
  read them, and are translated when drawn, by template.
- **Font:** Noto Sans SC (`assets/fonts/NotoSansSC-Regular.otf`, SIL OFL 1.1, 8.3 MB) is read from
  disk at run time, not embedded: `FASHIONCRAFT_ASSETS/fonts`, then `assets/fonts` in the macOS
  bundle's `Resources`, beside the program, under its `share/fashioncraft`, then the source tree.
  The four release packages copy it with its licence. It stands behind Inter, Archivo and Geist
  Mono in every family, so Latin text keeps its typeface. Without the file, Chinese text draws as
  empty boxes and the rest of the interface is unchanged.
- **Checks:** tests in `i18n.rs`, `chinese.rs` and `settings.rs` cover the templates, the glyphs
  and the Preferences window; `status_templates_and_menu_labels_have_chinese_names` requires
  every menu title and at least 95 % of the menu labels and status templates.
- **Limits:** the 1:1 print stays in English under the Chinese interface, as its fonts carry
  Latin text only; error strings shown in red stay in English; `scripts/zh_cn/GLOSSARY.md` holds
  the terms.

## v0.2.6 release preparation (`t3/layered-demo-v026-release`) — 3 December 2026

Prepared from `main` (`c7b8b1f`); not tagged, pushed or published.

- **`collar` schema text (`src/garment_spec.rs`):** the JSON schema now says `polo_rib` and
  `shirt_collar` also work on jackets, coats and jumpsuits with `set_in` sleeves (raglan still
  refused), as `garment_spec/outerwear.rs` already built them. Unit test
  `garment_spec::tests::a_coat_with_set_in_sleeves_takes_a_shirt_collar` (knee-length set-in
  jacket: `collar-stand`, `collar-fall`, `collar-stand-attach`, the `collar-roll` seam fold).
- **`wear_over` (`src/agent_build.rs`):** a garment worn over another now pastes into a column
  of its own on the 2D board, to the right of the pieces there and level with their top
  (`WEAR_COLUMN_GAP_M = 0.15`), instead of at the board origin, where `spread_on_board` scattered
  its pieces one by one. Pieces wrapped round the body itself (a wrap axis within 0.95 cosine of
  vertical and 12 cm of the avatar's axis: a jacket's bodice, a collar round the neck) now move
  out by `Command::Arrange` with the wrap widened by the push about the same axis; before, every
  wrapped piece stayed put, so a hooded jacket could never start clear over three draped layers.
  Sleeves wrapped round an arm still stay. Arrangement only: rest geometry is unchanged.
- **`FASHIONCRAFT_DEMO=layered` (`src/atelier/demo_layered.rs`):** 1440×810, English, dark
  theme, no network or Assistant. A 178 cm "Man · medium" from Create avatar (Quick and
  Measurements tabs, now demo targets `avatar.maker.tab.*` and `avatar.maker.make`), then boxer
  briefs (contoured pouch, charcoal), a polo with a shirt collar and a 3-button placket
  (off-white), cargo trousers with a waistband (olive) and a waist-length hooded zip jacket with
  set-in long sleeves (navy), each by `agent_spec(..., add)` and draped 3.5 / 7 / 8 / 10 s,
  guarded on the body and by `start_problem()`. Then 2D↔3D hover over each column, Body comfort
  X-ray with its dock panel focused and a 70° orbit, the Relaxed pose by
  `begin_pose_transition`, grain lines and seam chips on the board, a front-quarter orbit. The
  jacket is waist length: at hip length its wrapped hem crowds the trousers' waistband. The
  requested seam-allowance and notch toggles do not exist (`PatternDisplay` has none; the board
  draws allowances and notches whenever a piece has them, and GarmentSpec pieces have none), so
  the demo turns on `grain`, `seam_chips` and `names`. New `Step::CloseWhenRecorded` (first step
  of the script): with `FASHIONCRAFT_DEMO_RECORD=1` the window closes once the demo finished or
  stopped, after `review.md` and the video are written.
- **Tests:** `demo_layered::tests::the_layered_outfit_lays_out_in_columns_and_starts_clear`
  (default suite, ~7 s): the 178 cm man made as the window makes him; briefs, polo and trousers
  worn over each other undraped start clear; the jacket alone starts clear; four columns apart,
  seams within one garment. `the_layered_outfit_drapes_in_turn` (`#[ignore]`, 283 s on 2 CPU
  threads): 120 CPU steps per layer, then the jacket over all three, all four start clear. Stacking
  undraped layers under the wrapped jacket fails, so only the slow test checks the jacket's start.
- **Release text:** version `0.2.6` (`Cargo.toml`, `Cargo.lock`, `README.md` download links);
  README mentions the layered demo and no longer names commercial garment software. Screenshot
  and video URLs are still the previous ones. The demo itself was not run (GPU and window not
  used here).

## Post-merge review fixes (`fix/post-merge-review`) — 2 December 2026

Implemented on isolated branch `fix/post-merge-review` from `main` (`d5e14d8`) covering workflow gating and six review items, each with a regression test that fails without the fix:

- **Workflow gating (`CLAUDE.md`, `AGENTS.md`):**
  Added `CLAUDE.md` pointing to `@AGENTS.md` and recorded the branch/merge gating rules under `## Contributions` in `AGENTS.md` (branch from up-to-date `main`, never copy uncommitted changes across checkouts, compile with `cargo build --locked -j 2` and pass CPU tests per branch, separate review thread, owner approval before `main`).
- **Numeric pill focus guard (`src/atelier/board.rs`):**
  Extracted `tick_numeric_hud` and `show_numeric_hud` and gated key consumption (`Tab`, `Enter`, `Escape`) on `ctx.memory(|m| m.has_focus(hud_field_id(0)) || m.has_focus(hud_field_id(1)))`. When another text widget (Assistant chat, Property editor) owns focus, the numeric pill keeps following the pointer without stealing keys or committing/canceling; `show_numeric_hud` syncs `hud.focus = k` when `edit.has_focus()`. Verified by headless `egui::Context` regression test `fitting_editor::board::tests::numeric_hud_yields_keys_when_focus_moves_to_another_field`.
- **Bust-meridian local sagitta (`src/garment_spec.rs`):**
  Replaced the whole-torso `front(y)` difference in `Body::measure` with the breast-meridian local vertical sagitta along `x = ±0.085 * s` over `[floor_y + 0.68 * height, floor_y + 0.77 * height]` sampled every `5 mm`: `(zp - 0.5 * (z(yp + 0.06 * s) + z(yp - 0.06 * s))).max(0.0)`, and lowered `BUST_DART_PROJECTION` to `0.019 m`. Observed `bust_projection`: bundled mannequin `2.13 cm`, medium-cup woman (`MacroBody::typical(0.0, 28.0)`) `3.08 cm`, contoured curvy woman `3.59 cm` (all `> 1.90 cm`, receiving 2 bust darts on woven bodices and 0 on knit); 180.2 cm muscular man (`muscle: 0.85, weight: 0.7`) `1.09 cm`, average man (`MacroBody::typical(1.0, 28.0)`) `0.85 cm`, heavy man (176 cm) `0.00 cm` (all `< 1.90 cm`, 0 bust darts). Restored `a_shift_hangs_straight_from_the_underarm` to `mannequin()` and expanded `bust_darts_shape_a_woven_front_over_a_bust_only`.
- **Scoped coupled child realignment & parent–child seam centroids (`src/garment/sdf_arrange.rs`):**
  Added `conflicting_panels`, `child_sewn_outside_movable`, and `parent_child_seam_centroids`. `separate_for_ogc` now restricts coupled-child expansion to children of conflicting parents that themselves conflict, skips axial `realign_coupled_child` whenever a child is actively sewn to another stationary panel outside `movable` (such as a collar shared across front and back), and computes `seam_p`/`seam_c` exclusively from seam pairs directly linking `parent_idx` and `child_idx`. Verified by `garment::sdf_arrange::tests::realign_coupled_child_uses_only_parent_child_pairs_when_seam_spans_front_and_back` and `editing_front_away_from_neck_keeps_shared_band_collar_stationary_during_ogc_separation` in `tests/p1_sdf_arrange_and_comfort.rs`.
- **Stateless compaction & collision-free `fc_*` IDs (`src/assistant.rs`, `src/atelier/cli_process.rs`):**
  Updated `is_full_scene_summary` to reject `since_your_last_scene_summary` diffs and kept the latest full `scene_summary` together with every subsequent `scene_summary` diff (`i >= full`). Retained the latest distinct `(tool, canonical_args)` lookup for `more_tools` / `edit_ops` / `command_list` / `guide` while compacting older duplicate lookups. Added `assistant::next_tool_call_id` (used by `cli_process::response`) plus defense-in-depth collision bumping in `Conversation::openai_step` and `anthropic_step` so synthetic `fc_*` IDs never collide after `compact()` shrinks history past `MAX_MESSAGES`. Verified by three unit tests in `src/assistant.rs` and `stateless_cli_transcript_compaction_cuts_verbose_history_over_50_percent` in `tests/p1_sdf_arrange_and_comfort.rs`.
- **Minimum area threshold on `BodyComfort` hotspots (`src/agent_check.rs`):**
  Added `share_of_piece_over_limit_percent` (hotspot area divided by panel rest area, capped at `100%`) to each comfort hotspot entry and gated `Tight (...)` problem reporting on `h.ratio >= body_comfort::SHOW_RATIO && significant(&entry, limit_kpa)` (`>= 1%` of piece area or `>= 2×` zone limit), routing sub-threshold over-limit pinpricks to `small_spots`. Verified by `agent_check::tests::comfort_hotspot_requires_minimum_area_or_double_limit_to_flag_problem` and `check_garment_matches_body_comfort_within_0_01_kpa_and_catches_neck_tightness`.
- **Multi-layer `separate_for_ogc` spatial acceleration, scoped panel diffs & preflighted `ResetSimulation`/`Undo` (`src/garment/sdf_arrange.rs`, `src/atelier.rs`, `src/atelier/agent_base_tools.rs`, `src/atelier/agent_tools.rs`):**
  Replaced `BTreeSet<[usize; 2]>` seam exclusions with flat sorted `ExcludedPairs`, added conservative lossless uniform spatial grid `PanelTriGrid` (`CELL_SIZE_M = 0.04`, `MAX_CELLS_PER_BOX = 64` + `oversized` fallback) with AABB overlap tested before seam exclusion in `panels_overlap_or_close`, `conflicting_panels`, and `separate_for_ogc`, scoped `conflicting_panels` to `candidate_scope` (`edited_scope` + direct coupled children) so untouched lower layers stay stationary and un-scanned, tightened `open_scope` detection to true vertex penetrations and triangle intersections plus layer-stratified `panel_avatar_margin`, and added `ArrangeOptions::max_wall_time` (`1500 ms` in `separate_ogc_for_panels`, `800 ms` in `lay_new_piece`). In `atelier`, added `snapshot_panel_signatures`/`changed_panels_since` so `apply_build`, `draft_garment`, `garment_spec`, `Undo`/`Redo`, and other `command_run` edits pass exact changed panel IDs instead of `&[]`; preflighted `ResetSimulation` via pure `preflight_reset_project` before calling `install_compiled_project` when starting from a valid drape (keeping live `history.undo`/`history.redo`, compiled `scene`, selection, and drape completely untouched if multi-layer reset still collides); avoided returning `Err` after `Undo`/`Redo` already mutated history; and extracted `classify_simulation_problem` so mid-drape `"numerically unresolved"` pinches do not falsely report `"Cloth starts inside other cloth"` or trigger unnecessary `simulation.reset`. Verified by new unit tests `garment::sdf_arrange::tests::panel_tri_grid_matches_brute_force_overlaps`, `garment::sdf_arrange::tests::multi_layer_outfit_separate_for_ogc_stays_fast_and_scoped` (24 panels, 4 layers, `>5,000` triangles, `1.27 s` debug across all 3 `sdf_arrange` tests), `fitting_editor::agent_base_tools::tests::simulation_problem_distinguishes_initial_intersection_from_mid_drape_unresolved`, and `fitting_editor::agent_base_tools::tests::preflight_reset_project_validates_without_mutating_source_project`.
- **Verification & limits:**
  CPU-only verification (`RAYON_NUM_THREADS=2`, `-j 2`, `--test-threads=2`): after the multi-layer commit (`1dcbe56`), `garment::sdf_arrange` (`3 passed, 0 failed`), `tests/agent.rs` (`8 passed, 0 failed`), and `tests/p1_sdf_arrange_and_comfort.rs` (`5 passed, 0 failed`) passed; after the `preflight_reset_project` follow-up, `cargo fmt --all -- --check`, `cargo clippy --locked -j 2 --features desktop --all-targets -- -D warnings`, `agent_base_tools::tests` (`2 passed, 0 failed`), and `tests/command_registry.rs` (`7 passed, 0 failed`) all passed. Earlier full `--no-default-features` suite prior to the multi-layer fix passed `1,198 passed, 0 failed, 2 ignored`. GPU smoke and demos were not run.

## Dock workspace, Assistant P1, SDF Arrangement/Comfort & CLI `TMPDIR` isolation — 2 December 2026

Read [agents.md](agents.md), [garment-spec.md](garment-spec.md) and [ux-dock.md](ux-dock.md). Integrated onto `main` from `t3/ux-preview-v1`:

- **Temporary-folder resilience & CLI `TMPDIR` isolation (`src/document.rs`, `src/avatar_import.rs`, `src/session_protocol.rs`, `src/atelier/cli_process.rs`, CLI adapters):**
  Added `document::temp_dir` / `tempdir` / `tempfile` (falling back to `/tmp` on Unix if an inherited `TMPDIR` directory was removed after startup) and `cli_process::isolate_temp` so spawned Assistant CLIs (`agy`, `claude`, `codex`, `gemini`) receive a live working directory and `TMPDIR` (`TEMP`/`TMP` on Windows). Also synchronized `README.md`, `ROADMAP.md`, `AI_START_HERE.md`, and manuals (`docs/garment-spec.md`, `docs/agents.md`, `docs/ux-dock.md`).
- **Assistant & attachments (`src/attachments.rs`, `src/assistant.rs`, `src/atelier/assistant_ui.rs`, CLI adapters):**
  `attachments::from_bytes` inspects image signatures (`image::guess_format`, TGA by extension) up to `MAX_PIXELS` with a 1 GiB decoder budget, row-downsampling non-interlaced PNGs over 1568 px via `png` to avoid multi-GB intermediate buffers. Files sent without text reuse the user's prior chat language (`agent_eval::language_of`). `Kind::of` now inspects tool arguments (`measure_fabric` and mutating `points_of_measure` actions ask as edits; `save_project` writes copies safely via `save_document_copy` and flags `overwrite: true`). `assistant.rs` drops refused Claude turns, retries once on `max_tokens`/`length`-truncated tool calls, normalizes empty/refused OpenAI turns, enforces a strict `tool` enum in Codex `--output-schema`, logs answering provider/model/CLI diagnostics (`Event::Answered`, `Event::Log`), and adds `compact_stateless_messages` / `stateless_transcript` to prune superseded verbose read-only payloads on stateless CLIs while leaving prompt-cached `cli_process::transcript_blocks` byte-stable.
- **Pattern Compiler P1 (`src/garment_spec.rs`, `src/garment_spec/polo.rs`, `src/garment/presets.rs`):**
  `Body::measure` adds `bust_projection` (`BUST_DART_PROJECTION = 0.025 m`) so bust darts are cut only over contoured busts and never over flat/muscular chests, decouples sleeve/cuff 2D rest length from 3D arm-clearance placement (preserving wrist reach without stretching cuffs), supports curvy short-waisted figures (`underarm` bounded by `UNDERARM_ABOVE_WAIST`) and `waist > hip` blocks, adjusts drafted back necklines (`presets::neck_corners`), and adds native `kind: polo` / `shirt` drafting (`polo_rib` `LineFold` collar, two-piece `shirt_collar` `SeamFold`, `placket` / `single_breasted` front openings with button/buttonhole tacks, ribbed cuffs, and `tipping_stripes`). `neck_ring` starts above the highest neckline-chain endpoint (`chain_top`) so the bodice never collides into the upright collar wall.
- **CPU SDF Shell Arrangement & 9-Zone Comfort in `check_garment` (`src/garment/sdf_arrange.rs`, `src/body_comfort.rs`, `src/agent_check.rs`):**
  Pure-CPU `SdfShellArrange` clears avatar neck/shoulders (`Lay::Up`), projects panels onto remeshed hosts with bounded extrapolation (`Lay::Over`), performs coupled 3D-only OGC separation (`separate_for_ogc`) across edits/resets without changing 2D rest geometry, and ramps open `> 5 cm` seams implicitly (`0.25 -> 0.60 -> 1.00`, always restored to `1.0`) without post-Newton position projections. `BodyComfort` static evaluation (`evaluate_static`) is unified into `check_garment` (`report["comfort"]` + `SHOW_RATIO` hotspot warnings). Verified on CPU (unit + integration + desktop UX build); GPU smoke and demos were not run.

## UX preview: dock, rail, hover sync, numeric pill and simulation states — 30 November 2026

Read [ux-dock.md](ux-dock.md). Presentation only. The right column is a dock (`dock.rs`): a
drawer of pinned panels, a 36 px icon rail, flyouts and floating windows; Body comfort, the
Assistant, Avatar (pose and measurements), Library and History moved from loose windows into
it. The 2D → 3D hover now reaches 3D (`hover.rs`), comfort hotspots on seams select the seam,
`Tab` opens a numeric pill while drawing (`board_hud.rs`), the simulate button and status bar
follow five states (`rest::SimUiState`), an empty board offers four starts
(`board_welcome.rs`), and light-theme text on accent, selection and warnings reaches 4.5:1.
`FASHIONCRAFT_UX_PREVIEW` (or "UX Preview" in the program's path) keeps a separate session
folder. Verified on CPU only (unit tests); the GPU smoke and demos were not run for this change.

## Straight-arm draping A-pose and wrist-length sleeves (B15) — 29 November 2026

Read [garment-spec.md](garment-spec.md#the-straight-arm-draping-a-pose). Every MakeHuman body
now rests with straight arms: `MacroTargets::make` ends with
`avatar_maker::straighten_rest_forearms` (after the morphs and the front contour, before the
floor), which skins the body with Anny's rig and `rest_forearm_rotations` (forearm swung about
its elbow hinge to 4° of flexion, wrist bend kept to 5°, thumbs forward) and carries joint
helpers with the bone nearest their joint, other helpers with the bone nearest them, so fitted
parts (`MadeBody::fit`) follow. The pose stays `Pose::default()`, so `body_landmarks()` and the
landmark-based GarmentSpec and anchors keep working. The bundled mannequin and its landmarks are
regenerated by `examples/prepare_mannequin.rs` (deterministic, same SHA-256 of `base.obj`, only
the 3,882 forearm and hand vertices moved; `measurements.json` gains `rest_pose`);
`scripts/prepare-avatar.py OUT_DIR` keeps the source-pose extraction. `base.obj`,
`macro-targets.bin` and `anny-rig.bin` are untouched. Measured on the mannequin: abduction 39.6°
(unchanged), elbow flexion 4.0° (was 46.9°), wrist 1.35 cm in front of the shoulder (was
18.45 cm). The rig's mid-forearm twist joint, the midpoint of an upper-arm and a little-finger
vertex in `anny-rig.bin`, now always takes its landmark line (elbow → wrist at 0.497): with that,
a rig rebuilt on a straightened body has no bind-pose drift (0.0000 mm) and straightening again
is a no-op. Pose presets: `Rest`, `Arms down` (12.2° out), `T-pose` (89.6°, no forearm term),
`Relaxed` (new; 14.7° out, elbows bent 27.6°) and `Step` (`PRESETS`; `Arms forward` still opens but is
not offered; Spanish "Relajada"). `avatar_landmarks::estimate` searches the hands down to
mid-thigh and aims the arm at the fingertip along it.

`GarmentSpec`'s `Body` gained `wrists` and `wrist_girth`. Long set-in sleeves (dresses, tops,
jumpsuits, jackets) and long raglan sleeves now run with their cuff to `WRIST_GAP` (2 cm) above
the wrist, their hem round the wrist with 8 cm ease (at least 23 cm on a 1.75 m body, at most
0.85 of the width; a raglan's at least 0.70 of its width, so its edges start below the
forearm); the "sleeves stop above the elbow" note is gone. `PanelWrap` gained the
optional `taper_per_m` (skipped when absent, so saved templates read and write as before): the
sleeves' starting tube narrows toward the hem about the same axis, so a narrow hem still starts
wrapped round the forearm with its underarm edges below it. `presets::sleeve_on_arm_reaching`
places a sleeve whose length depends on where its cap starts. GarmentTemplate v2, FittingProject
v1 and Project v1 are otherwise unchanged. `tests/straight_arm_pose.rs`, `tests/wrist_sleeves.rs`
and `avatar_maker::tests` cover the pose, the presets, the drift and the sleeves on the 1.75 m
mannequin and the 161 cm avatar (every long sleeve ends 1.8–2.0 cm above the wrist with no cloth
inside either body). `tests/avatar_animation.rs`'s forearm square allows for the sloping forearm.

On the release `spec-bench` (CPU, 8 s cap, the 1.75 m mannequin) `long-sleeve-flare-ankle`
(22/22 seams, widest 2.9 mm, at rest 5.0 s, now with wrist-length sleeves), `hoodie-raglan`
(22/22, 3.2 mm, 5.0 s), `jumpsuit-zip` (25/25, 5.0 mm, 1.75 s; it closed 24/25 before),
`cape-stand` (10/10, 3.3 mm; it failed on a 16.6 % strain spot before), `boxer-briefs-pouch`
(16/16, 2.9 mm, 2.25 s) and `bikini-set` (12/12, 1.7 mm, 1.5 s) pass the check with no cloth in
the body. Two do not, both borderline: `bomber-cropped-leather` closes 27/27 seams with nothing
inside but its stand collar is strained 9.4 % at the attach (leather's limit is 8 %; with 25 cm
woven cuffs it passed in one run and failed in the next after landmark changes in the last
binary digit; at 23 cm the cuffs themselves were strained 11 %), and `leotard-colorblock`
closes 11/11 with nothing inside but still moves at the cap (1.0 cm/s on average, up to 10 cm/s
at the back; it was still moving at 16 s). Its pattern is the same as on the source-pose
mannequin and it stays at least 7.3 cm from every moved vertex; the same code on the old
mannequin rested at 7.0 s. Its settling is that sensitive: `tests/garment_spec_v3.rs`'s leotard
check (10 s, dev profile) passes with the final assets, and failed on the settling criterion
alone with assets whose torso landmarks differed in the last binary digit. That file's bomber
and hoodie drape now runs 0.5 s instead of 0.3 s: the bomber's right shoulder (its weak corner,
now carrying sleeves twice as long) is 10.8 mm open at 0.3 s and 9.8 mm at 0.4 s. Not yet done: the GPU bench, the petite avatar on the bench, the leotard's
residual back flutter and the bomber collar's margin.

## Body comfort view and clean adult avatars — 29 November 2026

The 3D workspace now includes a **Body comfort (X-ray)** mode (`Alt+8`, the header `"X-ray comfort"`
chip, and `Display › Fit maps › Body comfort (X-ray)` via `CommandId::BodyComfortMap`).

- **Pure CPU contact-pressure field (`src/body_comfort.rs`):** accumulates the pressing normal
  reaction `-dE/dx` of every active cloth–avatar OGC barrier contact using the same canonical
  contacts, contact radius, stiffness and seam exclusions as `VbdSolver`, divides by vertex
  tributary area (`A_i = (1/3) Σ A_T`), applies one-ring area-weighted smoothing rescaled to
  preserve total normal force, and tracks an EMA across completed physical steps (`ComfortTracker`
  on `render::Viewport`: seeds immediately on first evaluation, new drape or time jump backwards;
  caches unchanged steps; caches failure states so bad inputs are not retried every frame).
- **Zones, hotspots & cause attribution:** eight geometric body zones with design-default comfort
  limits (`Neck & clavicle`, `Axilla`, `Anterior groin & inseam`: 1.0 kPa; `Bust / chest`: 1.5 kPa;
  `Waistline`, `Iliac crest / hip`, `Upper thigh`: 2.0 kPa; `Glute`: 3.0 kPa; fallback `Other`:
  2.0 kPa), connected hotspot clusters ranked by `p95` pressure and discomfort ratio `P95 / limit`,
  cause attribution by persistent seam / panel / boundary / trim IDs (never vertex indices), and
  membrane vs line (`seam`, `elastic`, `trim`, `edge`) load split.
- **Renderer & overlays (`src/render.rs`, `src/atelier/garment_display.rs`, `src/atelier/chrome.rs`):**
  9-stop linear-RGB thermal ramp on the avatar mesh plus an X-ray translucent wireframe shader for
  the garment (opaque trims, construction lines with halo dimmed behind the body, prints hidden),
  thermal legend (`kPa` + `mmHg` + 2 kPa reference line), up to 7 non-overlapping hotspot callouts,
  live avatar hover probe and collapsible Comfort inspector card.
- **Limits & verification:** model estimate from the solver's OGC contact barrier force, not a
  calibrated lab interface pressure; zone thresholds are design defaults; elastic lines carry panel
  attribution (`"{panel} · elastic"`), rectangle panels lack boundary IDs (all drafted garments use
  polygon panels), and zone classification assumes meshes taller than 0.8 m. Verified in
  `tests/body_comfort.rs` (8/8 pass on CPU: Laplace `P = T/R` `-2.14 %` and pin equilibrium
  `6.3e-4`, settled cloth weight `+0.00 %`, rigid-motion objectivity `2.4e-14` relative, zero without
  contact, EMA seeding/caching/convergence, denim vs jersey ordering, ID-only attribution).
- **Clean adult avatars (`src/avatar_look.rs`, `src/atelier/avatar_library_ui.rs`, `avatar_maker_ui.rs`,
  `tests/avatar_look.rs`):** adult (`18+`) avatars in `make_look`, `Avatar library`, thumbnails and
  `Create avatar` now render clean bare skin with `look.underwear = None` (including legacy saved
  adult `.look.json` files with `removable: true` skipped in rendering/thumbnails), while minor
  presets (`< 18`: `Girl · 8`, `Boy · 8`) keep non-removable torso modesty coverage. Removed
  `ToggleAvatarUnderwear` and `without_underwear` from menus/commands/palette/`agent_base`.

## Underwear and swimwear (GarmentSpec `underwear`) — 29 November 2026

Read [garment-spec.md](garment-spec.md#underwear-and-swimwear). `Kind::Underwear` builds boxer
briefs, briefs, a bralette or a bikini (`src/garment_spec/underwear.rs`), adapted from the MIT
FreeSewing designs `bruce`, `uma`, `umbra` and `bee` (part structure and proportions re-expressed;
`THIRD_PARTY_NOTICES.md`). `GarmentSpec` gained `underwear` (`UnderwearStyle`: `boxer_briefs`,
`briefs`, `bralette`, `bikini`) and `pouch` (`Pouch`: `flat`, `contoured`, `full`), both
skipped when absent, so earlier specs read and write as before; `resolve_style` reads
`underwear`, `boxer_briefs`/`boxers`/`trunks`, `briefs`/`panties`/`bikini_bottom`,
`bralette`/`bra`/`bikini_top` and `bikini`/`underwear_set`, all cut from `stretch`. `pouch` or
`underwear` on another kind is an error; jacket fields, `slit` and `style_cuts` on underwear are
errors, the dress fields are left out with a note. No document format changed.

Boxer briefs have a back with the backs of the legs, two side fronts with the fronts, a gusset
sewn along its sides to the side fronts (bruce's inset seam) and an interfaced waistband; `flat`
sews the side fronts down a centre seam, `contoured` (default) and `full` set in a pouch whose
convex sides and the side fronts' mirror-image edges are exactly as long and hold a dome. Briefs
are a front, a gusset and a back with `leg_cut`; the bralette is two cups whose sagging bases are
sewn to an underbust band, straps cut on at the cups and sewn at the shoulders to back straps,
which are sewn to the back band. Pieces start wrapped round the pelvis or ribcage (2 cm clear of
the avatar and, in front of the groin, of a 2.5 cm bulge), the bottoms 8 cm above their waist
line: nothing hangs underwear from the shoulders, so it falls while its seams close (within a
tenth of a second), and a waistband cut from the knit then slid steadily down over the hip; the
interfaced band stops within 3 cm of its line. `carries_weight` now also stiffens `elastic-end-*` seams (the
underwear waistband's ends); `src/garment_spec/style.rs` and `src/atelier/avatar_shape_ui.rs`
only gained the `Kind::Underwear` arm their exhaustive matches need.

On the release `spec-bench` (CPU, 8 s cap) `boxer-briefs-pouch` and `bikini-set` close every seam
with no cloth in the body and pass the check (16/16 seams, widest 2.9 mm, at rest 2.25 s, 63.8 s
wall; 12/12, 1.7 mm, 2.75 s, 48.7 s). `tests/garment_spec_underwear.rs`
(CPU) compiles every style on the mannequin and the 161 cm avatar, audits the seams, checks the
start against both avatars and a 2.5 cm groin bulge, and drapes flat and contoured boxer briefs
on the mannequin given a 2.6 cm groin dome: both close every seam under 6 mm with nothing inside
the body, and the contoured pouch's peak strain over the dome is lower (2.5 % against the flat
front's 7.1 %). Not yet
done: leg bands, the GPU bench, the petite avatar on the bench, a measured elastic.

## Outerwear drape polish (B5.4) — 29 November 2026

Read [garment-spec.md](garment-spec.md#v3-on-the-cpu-29-november-2026). The v3 jackets, jumpsuit
and cape now close their side, underarm, raglan and hood seams on the CPU: their starts and a few
drafting values changed, no format did (`src/garment_spec/outerwear.rs`, `lower.rs`; `Draft`
gained `wraps`, pieces placed at their origin but bent round the body, in `garment_spec.rs`).
A jacket's or jumpsuit's shell starts wrapped half round the torso (`outerwear::TorsoWrap`, an
elliptical wrap deepened until it clears the avatar's vertices by 2 cm), its bands sharing the
wrap; set-in and raglan jacket sleeves are 40 cm across on the mannequin (0.34 × scale + 6 cm);
raglan sleeves start wrapped over the upper arm (`raglan_placement`), their hem as wide as a
set-in sleeve's and stopping, with the cuff, 4 cm above the elbow from where the underarm sits;
hoods start beside the head; rib cuffs are 0.90 of the hem from a knit and as long as the hem
(not eased) from a woven; the cape's hem clears the arms and hands down its whole side line and an
open cape is fastened at the throat (`front-clasp`, the fronts' top 3 cm); cargo trousers'
pockets are 14 × 19 cm, 3 cm from the outseam at their bottom. On the release `spec-bench`
(CPU, 8 s cap) the bomber, raglan hoodie and cargo trousers pass the check and the colour-blocked
leotard still does; the jumpsuit closes 24/25 seams (its right shoulder's neck end 7.8 mm open)
and the cape all 10 but fails on one 16.6 % strain spot, both at the back's right neck corner
(an asymmetric one-triangle mesh corner carrying the weight). `tests/garment_spec_v3.rs` drapes
the bomber and the hoodie for 0.3 s and asserts every seam under 1 cm and nothing inside the
body, checks the woven and knit cuffs and the cargo pockets' distance from the outseam.

## GarmentSpec v3: jackets, trousers, jumpsuits, capes — 29 November 2026

Read [garment-spec.md](garment-spec.md#garmentspec-v3-jackets-trousers-jumpsuits-capes) and the
status note of [garment-archetypes-blueprint.md](garment-archetypes-blueprint.md). This branch
merges the GarmentSpec v2 bodysuit and style cuts, the fabric strain limits, the `add_trim`,
`place_graphic` and `attach_prop_3d` tools, the photo-to-spec eval fixtures and the blueprint,
and adds `Kind::Jacket`, `Kind::Trousers`, `Kind::Jumpsuit` and `Kind::Cape` with the fields
`sleeve_style`, `collar`, `cuffs`, `hem_band`, `front_opening` and `pockets`
(`src/garment_spec/outerwear.rs`, `src/garment_spec/lower.rs`). Styles written as the kind
(`bomber`, `hoodie`, `coat`, `shorts`, `cargo`, `overalls`…) resolve to their fields before the
spec is read (`garment_spec::resolve_style`, through a `#[serde(remote = "Self")]`
deserializer that keeps `deny_unknown_fields`). A zipped front is sewn shut and draws its zipper
through `agent_build::add_trim`; pockets go on through `add_detail`'s patch-pocket engine after
the template is made (`garment_spec::details`). `tests/garment_spec_v3.rs` covers compile, audit,
initialization on the mannequin and the 161 cm avatar, a few CPU steps, the colour-blocked
leotard's check after a CPU drape, and a "cyber bomber" built with the trim, graphic and prop
tools. GarmentTemplate v2, FittingProject v1 and Project v1 are unchanged. Limits are listed in
garment-spec.md (no lapels, shirt collars, welts, button fronts, two-piece sleeves or corset;
long sleeves stop above the elbow; ribs are not a calibrated knit).

## Editing sewn boundaries — 28 November 2026

Read [authoring.md](authoring.md#editing-sewn-boundaries). `SplitBoundary`, `RemovePoint` and
`DartCutSew` now accept boundaries with seams (1:1 and M:N chains, reversed, partial, eased),
notches, allowances, target lengths, grade rules and points of measure, rewriting them inside the
same `apply` transaction. Seam references are carried by `garment/seam/rewrite.rs`
(`remap_boundary`, `cut_seam`); grade rules by `grading/apply.rs` (`rules_after_split`,
`rules_after_join`, `rules_for_points_on_edge`, `remap_notch_rules`); the authoring glue is
`authoring/sewn_edit.rs`. No document field was added: GarmentTemplate v2 and FittingProject v1
files read and write as before. `tests/sewn_edits.rs` checks seeded random splits, curves, darts
and deletions for sewn length, notch position, audit report, size outlines, points of measure and
exact undo. `seam::audit::report` no longer fails on documents with seam strengths, tears, folds,
zippers or inactive seams. Limits: a sewn curve's split or join nudges one handle by about the
sampling error (hundredths of a millimetre) to keep the sampled length exact; a point off the line or curve of its
sewn/notched/targeted boundaries cannot be deleted; a dart leaves the facing stretch of the other
side unsewn and is refused by seams with tears or zippers; the inspector's dart dialog
(`atelier/authoring_ui.rs`) still only offers unsewn boundaries.

## Workshop DXF and cutting data — 28 November 2026

Read [dxf-aama-astm.md](dxf-aama-astm.md). The DXF-AAMA/ASTM reader matches the piece keys on
every layer, so `Piece Name:` on the annotation layer 15 names the piece (fixture
`tests/fixtures/dxf-aama/handmade-layer15-aama.dxf`). The writer now gets buttons as drill holes
(13), buttonholes as internal lines, the fold line (6), `Category:` and notes (15); layers 6 and
13 are declared only when used, so the sample files are byte for byte as before. Each panel
stores `cutting: CutInfo` (quantity R/L, fold boundary, category, notes), edited in the Piece
inspector (`atelier/cutting_ui.rs`, `Command::SetPanelCutting`), read by the export, the import
and the 1:1 PDF label. It is excluded from `same_physics`, `only_appearance_changed` and the
fitting mesh signature (`tests/cutting_data.rs`). Limits: a piece cut on the fold stays drawn and
simulated as a half (no live symmetric edit); a renamed fold boundary is ignored, not migrated;
imported drill holes are still not kept (no drill-hole object in the model).

The 2D board draws every piece's grain line with an arrow at each end, turned with the piece
(`board_display::board_grain_line`, the export's `markings::grain_line`; toggle **Grain lines**
in the view settings). The 1:1 PDF does not draw grain lines yet.

## 2D board visual redesign — 28 November 2026

The 2D canvas has two surfaces, Graphite (default) and Paper / cutting table
(`PatternDisplay::paper`, saved as `white_sheet`; colours in `PatternDisplay::colors`). Only the
board changes; panels keep the theme. The grid is metric in three levels, 10/50/100 mm, thinning
out with zoom (`board_display::grid_levels`, `grid_tier`); the rulers follow the surface.

Pieces draw a translucent fill, the sewing line leading and the cutting line outside it when the
piece has an allowance; selection is fuchsia and nothing else is. The label is inside the piece
(name, then `board_display::cut_label` from `CutInfo`, English/Spanish), fitted to the outline's
width at its middle (`level_span`) and laid out with the grain line so they never cross
(`label_layout`). Limit: the allowance band between the two lines is not filled (egui fills only
convex shapes; the band would need its own triangulation).

Seams: colour by seam index (`seam_links::seam_color(seams, id, paper)` → `board_display::seam_tone`),
numbered chips beside every sewn edge (amber dot past 1.0 mm without ease, `seam_mismatched`),
2D dashed guides only for the chosen/hovered seam unless **Seam guide lines** is on
(`PatternDisplay::seam_lines`; the 3D toggle is unchanged). Length pills are placed together
over all pieces by `board_display::stagger`, clear of chips and of each other.

Pieces panel: `object_browser_ui::piece_list_row` (outline thumbnail via
`board_display::thumbnail`, `cut_badge`), the status line `sew_status`, and numbered chips in the
seam table (`seams_ui::paint_seam_chip`). Not done from the approved design yet: the Tools,
States and Print artboards (walk seams, notch types on the cutting line, fold brackets, body
guide names, allowance band fill).

## Vicu, the Assistant's mascot — 28 November 2026

`src/atelier/vicu.rs` draws the Assistant's vicuña (artwork in `assets/branding/vicu/`, see its
README section) in the toolbar button (it replaces the chat bubble; the fuchsia/amber dot sits on
its corner while the window is closed), the window's header, the new chat and over each answer.
`AssistantState` now tells **Thinking** (waiting for the model) from **Working** (a step or a
simulation runs); rings, ear pivots, timings and the system's reduce-motion setting are in that
module, with unit tests and a headless check that idle, waiting and reduced motion ask egui for
no repaints. Limits: reduce motion is read from macOS and Windows every 2 s and from GNOME once a
session (other Linux desktops: only `FASHIONCRAFT_REDUCE_MOTION`); the Windows call is not built
or tried here; the ear meant by "the far ear" is the right one (behind the forehead).

## Simulation speed and settling — 22 November 2026

Read [simulation-speed.md](simulation-speed.md). Steps split by default (`max_substeps` 16,
parts share the iterations, `SPLIT_SHARE` 0.3 so a part's warm start fits its OGC ball): the
T-shirt is sewn at 1.04 s and at rest from 2.00 s simulated (2.64 s real on an M1 Max), where
`public/main` was still moving after 5 s. "Full-speed falls" is on by default; off caps a step
at four parts. Fabrics can set their own friction (`Material::friction`, mean of two cloth
sides, a fabric's own on the body). The CPU solver is about 40 % faster per step (`Jet`
subtraction and symmetric Hessians), friction terms are built only for pressing contacts, Apple
GPUs use subgroup reductions, and the GPU contact search skips avatar-edge queries. The ~3 mm
underarm seam gap is the seam spring's equilibrium, not contact (`examples/seam_gap_probe.rs`);
stiffer seams close it but rest later, so `DEFAULT_SEAM_STIFFNESS` is unchanged. On the GPU only
the first part of a split step re-detects sweep by sweep after the body moved.

## GPU recording with a moving body — 21 November 2026

Recording a take with GPU compute on let a walking leg pass through trousers; the CPU solver
kept the cloth in front of it. The recorder moves the body up to `BODY_STEP_M` (1.5 mm) per
step, while one OGC detection lets a vertex move at most 0.45 of its gap (under 1.35 mm inside
the 3 mm contact radius). The CPU detects again within a step when 1 % of the vertices reach
their bounds; `GpuVbd` detected once per step, so the leg gained on the cloth every step until
it crossed it.

`OgcWorld::set_fixed` now notes when the body really moves (more than 1 µm; a body posed again
differs by rounding). After such a move (a take, a pose change in progress) the next GPU step
reads its iterate back after every sweep and finds contacts again under the CPU's rule. With a
still body the step is unchanged, one detection and one submission: the 5 s settle of the walk
take below is byte for byte the one before the fix. Friction terms, rebuilt at each detection,
are computed in parallel (25 ms to 2 ms for the trousers below), which keeps the extra
detections cheap on both backends.

`tests/moving_collider.rs` sweeps a cylinder through a square of cloth at 1.1 m/s, stepped as
the recorder does: on the CPU (ordinary suite) and the GPU (`--ignored`) no cloth vertex enters
it and the middle of the cloth moves with it (before the fix the GPU let 119 vertices in).
`tests/gpu_recording.rs` now also checks that no cloth ends inside the raised arm; the GPU keeps
the cloth on the arm longer than before (5.1 cm against 4.0 cm; CPU 3.1 cm).

Walk take (`fc-take` in the video project: drafted trousers, 4035 vertices, the built-in walk,
2.6 s, 32 iterations, contact stiffness 2·10⁶, friction 0.3; Apple M1 Max), cloth vertices more
than 1 mm inside the body per walking frame, mean / most: GPU before 296 / 507, GPU now 68 /
160, CPU 58 / 104. Wall time, 5 s settle plus the walk, in the same conditions: GPU before 46 s,
GPU now 49–51 s; CPU 404 s at `75bcc49`, 200 s now with the parallel friction terms (the CPU
take is byte for byte the same). Both backends still let some cloth in at the knee. In the
cylinder sweep, run further than the test does, the same happens once the cloth folds onto
itself in front of the cylinder: a vertex between the body and a close fold gets a tiny ball,
stops, and the body overtakes it (OGC bounds do not account for the body's own motion). The knee
is probably the same case; it is not verified or addressed here.

## Editor transitions and workspace profiles — 26 October 2026

PR #111 merged as `07c4988`. The production cancellation and installation
paths now have direct CPU coverage, including state restoration and stale
worker-generation rejection. This supersedes the source-review-only status
below; [group placement](group-placement.md) separates that evidence from
the remaining full native interaction and concurrent-worker checks.

PR #114 merged as `fcc7356` after seven green checks at `da2f4ad`. Named
workspace profiles are available under Workspace → Workspace profiles. Five profile fixtures and the full desktop
CPU suite passed (110 tests, one optional preview ignored); strict desktop
Clippy passed. The source reservation on #113 is released. Review the existing
PR before claiming follow-up work; do not build a second profile store.

## Native SVG import and command palette — 26 October 2026

PR #107 merged as `260646b` after seven green checks at `3771fa9` and exposes
File → Import SVG patterns. [SVG import](svg-import.md) documents selection,
units, conversion losses, atomic preparation and CPU widget/save-reopen checks.
This supersedes the earlier reader-only UI status below. EXO-IO-011 (#103)
retains the full native interaction/installer acceptance boundary.

PR #110 merged as `742b4ef` after seven green checks at `d38e3d0`. The
[command palette](command-registry.md#find-a-command) searches twelve existing
commands through the shared checked adapter. EXO-UX-002 (#109) retains native
input-isolation acceptance; CPU palette fixtures are already implemented.
Both source reservations are released. Review the merged code and remaining
evidence before claiming work, rather than creating duplicate integrations.

## Group placement integration — 26 October 2026

PR #105 merged as `2f9f9c5` after seven successful checks at `4a4340a`.
Shared-pivot group transforms and bounded visible/through 3D marquee selection
are implemented. [Usage and limits](group-placement.md) document the pivot,
flat-arrangement reset, sampling budget and cancellation behavior.

EXO-UX-004 (#104) remains open for complete Atelier cancellation/generation
acceptance. Backend and helper/widget tests pass; full native interaction was
not run. The source reservation is released. Obtain an accepted claim before
adding missing evidence; do not reimplement the already merged feature.

## Physical SVG reader — 26 October 2026

PR #101 implements EXO-IO-001, merged as `dcbc3154` after seven successful
checks at `4aea2c3`. Nine focused CPU fixtures cover physical dimensions,
transformed curve error, malformed/resource-limited inputs, editable conversion,
preserved drape, undo/redo and save/reload. The strict reader and prepared edit
are documented in [SVG import](svg-import.md); they do not add a desktop dialog.

EXO-IO-011 (#103) is the reviewed native integration follow-up. Reuse the reader
and existing authoring installer, display dimensions and losses before Apply,
and preserve the distinction between prepared-edit tests and full native-window
acceptance. The reader reservation is released. Obtain a fresh accepted claim
for UI work; do not duplicate parsing or advertise planned format support.

## Native command registry — 26 October 2026

PR #97 implements EXO-UX-001 with twelve typed commands routed through the
existing native adapter. It preserves Mikristian's original contribution from
#29 and adds accurate context, undo and failure behavior. All seven checks
passed at `a8c601f` before merge `c558dc6`. The reservation is released.
See [the command contract](command-registry.md) before implementing a palette
or automation caller: availability is a snapshot, worker submission is not
completion, and session export is not an atomic multi-file transaction.
CPU tests cover metadata, channel failure and export side effects; native GPU
window acceptance remains unclaimed. The dependent catalog tasks become
eligible through this documentation update, not automatically assigned.

## Avatar collision diagnostics — 26 October 2026

PR #96 implements EXO-AV-004. Properties → Simulation → Avatar collision
diagnostics inspects the actual static collision surface and optionally checks
the captured cloth state through an independent CPU VBD constructor. No solver
step, cache warming, geometry repair or collision approximation is introduced.
The bounded background request reports freshness, source identity, referenced
bounds and topology warnings. See [coverage and limitations](avatar-diagnostics.md).
Passing initialization does not certify global containment or static avatar
self-intersections; the existing sewing exclusions still apply.

Merged as `42addbc1c1c66aff5fe711112c3f6ed4685dc13b` after all seven checks
passed at `0438b63cd41a036ec9b4bde245dd6d97ebb90e0b`. Local evidence: five
CPU backend tests, 87 active desktop tests (one optional preview ignored) and
strict Clippy passed. Three named-widget tests cover real asynchronous jobs,
pause requirements, stale samples, failed initialization and disconnect/retry.
No native GPU/window appearance claim. Issue #20 records the accepted release;
the catalog completion is maintained separately from file ownership.

## Native DXF pattern import — 26 October 2026

PR #92 implements EXO-IO-010 on top of the generic reader from #88.
File → Import DXF patterns reviews source units, layers, closure and excluded
entities before appending selected outlines as ordinary unsewn panels. Changing
units or chord tolerance invalidates the previous reviewed selection. CAD +Y
maps to decreasing material V. Nested, touching and overlapping selected paths
are rejected instead of inferred as holes or cut/sew alternatives.

Preparation compiles the whole garment before recording one undo entry; the
existing installer preserves unchanged panels and invalidates dependent caches.
The source file is no longer needed after saving. The six-file implementation
and limitations are described in [pattern import](pattern-import.md).

Merged as `d98e889a454ea049124259e275e5de8bfdc2bc48` after seven green checks
on `fb4e203e5098393d6a9d08ca294af40b8331eff2`, including portable Windows
packaging. Local checks: five backend tests, 84 active desktop CPU tests
(one optional preview ignored) and strict Clippy passed. Four named-widget
tests cover actual controls, including a long-layer-name regression. Native
OS picker/GPU visual acceptance remains unverified. No solver changes or
industrial DXF support are implied. The reservation was explicitly released
and confirmed on issue #90 before merge.

## Static avatar import — 25 October 2026

PR #74 implements EXO-IO-009: File → Import avatar accepts static OBJ, glTF
and GLB with an explicit geometry-only confirmation. CPU candidate preparation
validates and stages a canonical OBJ before replacing the scene. Authored
patterns, seams and live settings survive; draped state and undo history reset.
The existing portable asset writer preserves saved geometry after staging is
dropped. See [avatar import](avatar-import.md) for failure semantics and limits.

At source commit `39c61c9`, five import integration tests, fourteen existing
glTF/document tests and 69 active desktop unit tests passed locally (one
optional preview ignored). CPU and desktop Clippy passed with warnings denied.
Named-widget checks exercise confirmation, cancellation, errors and a small
window. Native OS pickers and GPU rendering were not exercised. No physics
algorithm changed. Dense import remains synchronous; scene selection, scale
conversion, texture import and animation remain unsupported.

PR #63 supplies the template browser used beside this workflow. PR #29's
command registry remains a separate contribution: review found a failing
`cloth-fit` Clippy check and error propagation that needs correction before
integration. Preserve its accepted ownership and consult issue #21.

## Final-state diagnostics — 25 October 2026

Task EXO-PHY-004 / issue #72 adds an opt-in **Sample final state** action to
the native Simulation inspector. It follows one accepted step and reports
final OGC contact count/separation when present, the free-DOF backward-Euler
residual in newtons, sample and detection cost, backend and freshness. The
sample is read-only: it clones the collision world before the fresh detection,
so it cannot warm the next step's cache or change the accepted trajectory.
Pinned vertices are excluded; no free vertices yields `None`, never a fake
zero; no contact term also yields an unavailable separation.

Residual definition: for free vertex `i`, `r_i = m_i (v_i+ - v_i-) / dt +
damping * m_i * v_i+ - F_i`, where `F` is the existing physical force at the
accepted positions with **final** contacts (gravity, membrane, bending, sewing,
contact and grab). The UI reports `sqrt(sum |r_i|^2 / (3 * N_free))`. It is an
unconstrained gradient, not a KKT/constrained-equilibrium or per-color
mixed-gradient certificate. The in-step `detection_ms` contact set is an
earlier query and is labelled separately.

Review of PR #66: its accepted-position detection and free-DOF residual
semantics are the useful precedent. This slice does not import its removal of
`src/vbd/audit.rs`, its large GPU-path rewrite, its authoring changes or its
final-separation rejection gate. The current audit, directional bounds, sparse
precision, predictor, collision coverage, contact refresh and rejection policy
are unchanged.

Implementation: `FinalDiagnostics` plus the one-shot solver method are in
`src/vbd.rs`/`src/vbd/audit.rs`; the worker owns a one-shot request/result slot
keyed by solver generation and a monotonic request id, and clears it when the
generation changes; `src/atelier/chrome.rs` provides the named control,
identity filtering and presentation. The worker slot is deliberately outside
the per-step `Latest` snapshot so a slow frame cannot lose a completed sample.
A request for a newer generation is kept queued until the worker accepts that
generation; results from older generations or older requests are ignored even
when physical timestamps match. A proper worker command channel would need
`src/atelier.rs`, which is outside this task's scope.

Validation (CPU only; no GPU or native window):

- `cargo fmt --all -- --check`
- `RAYON_NUM_THREADS=2 cargo test --locked --no-default-features -j 2 -- --test-threads=2`
- `cargo clippy --locked --no-default-features --all-targets -j 2 -- -D warnings`
- `cargo clippy --locked --features desktop --bin cloth-fit --tests -j 2 -- -D warnings`
- `cargo test --locked --features desktop -j 2 --bin cloth-fit final_diagnostics_tests -- --test-threads=2` (3 named-widget/presentation tests)
- `cargo test --locked --features desktop -j 2 --bin cloth-fit final_diagnostics -- --test-threads=2` (7 diagnostics transport/presentation tests)
- template validation for `two-panel`, `local-ease`, `tshirt`, `dress`,
  `curved-panels` and `partial-chain`.

The new `tests/vbd_final_diagnostics.rs` checks accepted contacts against a
fresh detection, the residual against a finite-difference objective with
contact, seam, inertia and grab terms, pinned normalization, state preservation,
the one-accepted-step contract and that sampling does not change the next
accepted trajectory.

Indicative medians of five steps on this machine (CPU test profile,
`RAYON_NUM_THREADS=2`): 16 vertices, step 3.93 ms / sample 0.30 ms; 60 vertices,
7.99 / 0.66 ms; 2,454 vertices, 155.68 / 26.61 ms. The sample is outside
`step_ms`, and the default step pays only one atomic request poll. These are
small local fixtures, not a portable performance gate; keep sampling opt-in.
A GPU-accepted state is audited on the CPU and labelled "GPU-accepted state /
CPU audit (GPU timings unavailable)"; no GPU residual or timing is claimed.
Sampling while paused advances one step, as stated in the button tooltip.
While playing, a sample becomes stale on later states; pause to inspect it.

At the compact contact barrier's activation radius the potential is only
piecewise smooth: a tiny penetration can carry a large accepted-side force
that a finite-difference step outside the support does not see. The sample
reports that force without regularizing or hiding it. Use final contacts
strictly inside the support for gradient comparisons; a boundary sample is not
a convergence measurement.

Branch: `FireflyTheReal:agent/exo-phy-004-final-diagnostics`
PR: https://github.com/erythrofr/ClothCraft/pull/76

## Construction preview follow-up — 23 October 2026

PR #38 now includes an auto-scaled, read-only board-space diagram in the
numeric inspector. A directed reference edge, current corner and proposed
corner make the operation visible before Apply. The diagram uses stable
boundary references and the same flat layout transforms as construction;
it neither remeshes nor reads simulation state. It is not a whole-contour
validity check. The normal transaction still validates geometry and seams.

CPU validation: all 49 desktop unit tests passed, one optional preview ignored;
this includes the three construction UI tests (labels, explicit Apply,
keyboard focus, rotated geometry and stale references). Desktop binary Clippy
passed with warnings denied. No native window or GPU was used. The earlier
revision of #38 had 12 green CI checks; the follow-up requires fresh CI.

## Numeric point construction — 23 October 2026

Task EXO-CAD-002 / issue #36 adds Project, Distance and Perpendicular actions
to the selected point's Piece inspector. It reuses the original Rust line API
from #26. `ConstructionRef` identifies a corner by panel ID and outgoing
boundary name; `Command::ConstructPoint` resolves both pieces in board space,
converts the result to target material coordinates and uses ordinary anchor
movement, compilation and history. No persisted schema or solver changes.

Signed fields are in millimetres. Projection and distance use an infinite line;
curved reference edges are rejected. Perpendicular offset starts at the
orthogonal projection and follows +90 degrees in numerical board coordinates.
The inspector previews coordinates; only Apply mutates the document. Other
pieces retain their board positions even when legacy layouts were implicit.
This is a one-time construction, not a live dimensional constraint. See
`docs/authoring.md` for the workflow.

The previous Freehand UI PR #35 was merged as `3bac583` after all 12 CI checks
passed. Catalog PR #37 records its completion and enables this narrower UI
task without touching the `src/atelier.rs` scope reserved by EXO-UX-001.

Validation: the baseline full CPU suite passed 305 tests including its doctest.
After this change, 37 targeted CPU tests pass (authoring, constructions and
drawing_commands, including six new construction cases); 48 desktop unit
tests pass with one optional preview ignored. The two new headless UI tests
check visible millimetres, explicit Apply, invalid input and text-field focus.
Targeted desktop Clippy with warnings denied, rustfmt and the release
`cloth-fit` build pass. This pass did not launch a native window or use the GPU;
native visual acceptance remains separate from these CPU checks.

## Freehand panel integration — 23 October 2026

PR #27's CPU fitter is merged at `8b69e5c`; its six CI checks passed before
merge. Task EXO-CAD-009 / issue #33 integrates it through `Command::Freehand`
and the 2D board's Freehand control. The new-panel transaction preserves
independent cubic controls, existing panel/seam IDs and material metres.
Preview and commit use contour validation; no solver/contact code changes.

The UI captures delivered pointer events, fits on release, shows the closing
edge and requires Create panel. Pending strokes are transient; committed
panels use the existing document/history pipeline. See `docs/authoring.md`
for gestures, bounds and limitations. Existing-contour editing remains
EXO-CAD-006, not part of this implementation.

Local validation: seven fitter tests and four freehand authoring tests pass;
46 desktop unit tests pass (one optional preview ignored), including pointer
capture, release outside the canvas, overflow and focus cancellation. Targeted
desktop Clippy is warning-free and the release `cloth-fit` binary builds.
A short native Windows check confirmed the Freehand controls and rejection of
a zero-area stroke. Native testing stopped when user input was detected; a
valid curved panel and its history/serialization are covered by CPU tests,
not claimed as a completed manual native drawing test. No solver benchmark
or private garment was used.

**22 October — shared Rust rewrite hub.** The owner selected this repository
as the native Rust coordination/integration point and explicitly requested
parallel agents and a task mailbox. Read [COORDINATION.md](history/clothcraft-rewrite-coordination/COORDINATION.md),
the [pinned EXO feature audit](exo-feature-audit.md) and
[67 atomic tasks](history/clothcraft-rewrite-coordination/TASKS.md). The first 16 task discussions are
linked from hub issue #8. The coordinator uses authenticated comment authors,
exclusive file/directory scopes, explicit release and a durable bot ledger;
it does not start agents, merge PRs or copy EXO's GPL source/assets. Thirty
coordination tests and five catalog tests pass locally. Live registration,
claim, duplicate rejection, heartbeat, review and release all passed, leaving
zero active claims. The CPU suite passes 288 tests and CPU all-target Clippy
is warning-free. See [validation](rewrite-hub-validation.md). The first original Rust
slice, [net material metrics](production-metrics.md), has five passing CPU
tests and a working `cloth-template metrics` CLI (public T-shirt: 0.7976 m2,
0.15952 kg). Production physics and the user's saved garment are unchanged.
The previous GitHub CPU run passed its tests but failed a new Clippy 1.99
lint. Constant-size chunk iteration in tests/examples now uses `as_chunks`;
the `drafting_tools.rs` correction matches FireflyTheReal's
[PR #4](https://github.com/erythrofr/ClothCraft/pull/4), head
`43018fc959b311a6029bb0ffc586619786938e50`, with attribution preserved.
The PR itself and the remaining PRs are not merged by this workstream.

**21 October — collaboration snapshot and basic editing.** The owner requested committing and publishing the accumulated prototype, practical editor fixes and an English contribution kit. Read [editor basics](editor-basics.md) and [contributor task briefs](contributor-kit.md). Two boundary clicks now expose a primary seam action near the pointer, including explicit easing consent. Clean view suppresses all 3D editing overlays without changing seams. Grab adds a connected-surface radius and strength: the old point grab is unchanged at radius zero; a brush divides the same stiffness budget 25% point / 75% mass-weighted radial attachments. These are implicit unary springs on CPU/hybrid GPU, with unchanged collision restrictions. Multi-panel contour selections move transactionally in board space; Delete removes panel groups with seam cleanup and undo. No new jitter correction, solver default, material law or collision law is promoted. Research adapters remain separate from the editor. The owner's open garment is not a benchmark input for this pass; the future benchmark will be prepared by the owner. Validation: 283 CPU tests, 44 desktop UI tests (one optional test ignored), warning-free CPU/desktop Clippy, 55 native authoring actions and a successful native Grab gesture. The opt-in GPU brush pull/hold/release passes force, contact-coverage, separation and motion checks over 36 steps. CPU/GPU trajectories are not equivalent; see the measured limits and reproduction commands in [editor release validation](editor-release-validation.md). The release executable is rebuilt. This snapshot includes the accumulated solver laboratory and the editing changes; private garment files and local run artifacts are excluded.

**20 October — five-column dress video delivered.** The owner requested a bounded 350-step visual comparison, not renewed autonomous solver development. See the recorded comparison section in [solver-lab](solver-lab.md). `solver_compare --record-states` exports render geometry and positions outside step timings; the Python recorder, CPU renderer and validator are reusable. Four CPU adapters complete 350 steps; XPBD fails positive-separation checking at its 289th diagnostic state (288 preceding checked states). The failure is clearly labelled in playback. All five 120-step positions match their respective historical captures exactly; the existing VBD control is preserved. Video: `output/solver-video-20261020/comparison-350steps.mp4`, 2560x1440 H.264, half-speed, 350 physical slots plus initial/final holds. `comparison.html` provides frame stepping and physical-time playback; hashes, raw traces and validation are alongside it. The new small contact oracle is not a dress column. Original garment, production physics and GPU kernels unchanged. Build, targeted CPU Clippy, rustfmt, recording checks, full video decode and visual checks pass. No GPU use, commit or push. Broad solver research remains paused pending discussion.

**20 October — final isolated certificate check; research paused.** Read [moving separating planes](moving-contact-separator.md) and [validation](moving-contact-separator-validation.json). A stronger opt-in continuous separation certificate rescues the synthetic step 479 in eight iterations (force residual 2.70e-9 N, decreasing energy, unchanged clearance). All six contact kernel tests pass. No long run, complete pull/release or dress validation with this final option; it is not promoted. The exact residual cache and earlier short protocols are documented below. Source, binary and reproducible isolated replay are archived under `output/moving-separator-20261020`. Production/editor/GPU and the user garment are unchanged by this research pass. The owner requested finishing only the pending experiment and then discussing the overall results; do not launch another matrix automatically.

**20 October — long-tail contact diagnosis and search-path repair.** Read [long-tail evidence](contact-long-tail.md). All four old constrained-search tails fail before 900 steps (369/539/489/780), despite the four successful 180-step protocols. Exact replay instrumentation shows swept EE violations and certificate exhaustion dominate the small accepted step; removing OGC bounds is not justified. Opt-in `--newton-path-repair` adds search-only swept linearizations, with no physical reactions, and rescues all four isolated failures (51–103 iterations). All four fresh 180-step pulling/held-release protocols pass unchanged physical/geometry/energy gates; matching trajectories remain exactly equal to the previous policy. The longer repaired eased-moving trajectory also fails at step 479; only steps 180–478 are accepted. Full-run gates remain false. Exact residual-sample reuse preserves all old diagnostics across four isolated rescues and a complete short run, avoiding 85.7–88.7% of residual evaluations. Nineteen targeted Rust tests, four passive-analysis tests and CPU all-target Clippy pass. Dense CPU reference only, 36–54 seconds on isolated difficult steps; not a realtime or dress fix. Production/editor/GPU and garment unchanged. Evidence under `output/contact-tail-20261020`.

**20 October — hard geometric residual search: four synthetic protocols pass.** Read [method/results](constrained-contact-search.md), [validation](constrained-contact-search-validation.json). A feasible primal working-set/null-space QR oracle minimizes the natural residual subject to linearized gaps and nonnegative reactions. The captured 79-variable optimum matches independent SciPy SLSQP. The SAME `--constrained-newton` policy passes all four 180-step sewn protocols (matching/eased, moving/held), with unchanged OGC/swept/full physical gates, max energy rise 2.004e-14 J and continued post-release motion. No scene-specific selection. Thirty-nine targeted CPU tests and all-target CPU Clippy pass; endpoint and prior bounded x/v replays are exact. CPU dense finite-difference oracle costs 311–513 ms/step on 16 vertices, NOT realtime, long-tail or whole-dress proof. Artifacts, two binaries, source and reproducible quality gate are under `output/constrained-residual-20261020`. Production/editor/GPU and garment unchanged. Next: longer tails and varied geometry/easing/timestep/mesh, then sparse/analytic search validated against this reference before whole-dress testing.

**20 October — reaction-bounded residual search.** Read [method/results](bounded-contact-search.md), [validation](bounded-contact-search-validation.json). Independent Rust QR working-set least squares agrees with twelve SciPy BVLS fixtures and a captured 79-variable contact matrix. Direct `--bounded-newton` passes 3/4 full sewn protocols, but regresses matching held; `--combined-newton --fallback-bounded` preserves the previous two passing trajectories exactly and rescues neither failure. No universal winner. The failed-matrix optimum requests a geometric gap of -1.024e-9 m; unchanged swept checks reject it. This is evidence to impose hard geometric inequalities in residual minimization, not relax clearance. Thirty-five targeted CPU tests, all-target CPU Clippy, formatting/diff checks and two exact endpoint baseline replays pass. Eight full runs, binary/source hashes and reproduction script are in `output/bounded-residual-20261020`. Dense 16-vertex CPU oracle only; production/editor/GPU and garment unchanged.

**20 October — unilateral contact transitions.** Read [method/results](unilateral-newton.md), [validation](unilateral-newton-validation.json). New research active-set search passes 2/4 full sewn pull/release protocols (matching held and 10% eased moving), compared with 1/4 for rank search. Both retain 1 mm separation and no measured post-release energy increase. Natural-residual direction solves isolated matching step 87 but regresses complete trajectories; combining candidates also regresses matching held. Keep all negative controls. Failure traces distinguish safe-but-nondescent trials from reaction-cone rejection. Thirty-one targeted CPU tests, all-target CPU Clippy, formatting/diff checks pass; two endpoint baseline x/v replays are exact. Source/binaries and 12-run reproduction are archived under `output/unilateral-newton-20261020`. Dense CPU oracle only, not realtime or whole-dress validation. Production/editor/GPU and garment unchanged. Next: constrained residual descent at zero reactions, retaining swept collision and full convergence gates.

**20 October — rank-aware contact search.** Read [method and results](contact-rank.md), [validation](contact-rank-validation.json). The captured 65-variable Newton system has rank 64 but an admissible SVD solution. An independent two-QR oracle matches it. `--rank-newton` plus actual physical convergence checks completes the 180-step eased moving-release protocol, with max energy rise 8.78e-15 J. Matching protocols fail at step 87; eased held fails at 133 on nonnegative reaction transitions. Incomplete inner QPs remain diagnostic search proposals, never physical acceptance. All geometry/swept gates remain. Not a dress/production fix or realtime backend (89.5 ms/step on 16 CPU vertices). Twenty-eight targeted CPU tests and all-target CPU Clippy pass. Endpoint baseline x/v replay exactly; editor/GPU/garment unchanged. Next: coupled nonnegative reaction active sets.

**20 October — coupled discrete-force pilot, not promoted.** Read [method and failures](discrete-contact-solve.md), [validation](discrete-contact-solve-validation.json). Opt-in `deforming_contact_probe --discrete-forces --newton-forces` separates discrete force rows from endpoint geometric constraints. A lagged geometric-QP proposal and a nonsymmetric finite-difference Newton proposal compete on residual merit under unchanged OGC/swept checks. Both isolated synthetic post-release energy peaks now become decreases with small force residuals. Full sewn trajectories still FAIL: redundant active rows block initial settling and pulling; no complete sewn release/fluency gate passes. Do not install this in the editor or claim a dress jitter fix. No GPU used; production and user garment unchanged. Next: coupled redundant-contact active sets and globalization, preserving all inequalities and the negative results. `contact_residual`/`contact_newton` are small CPU research modules; the dense finite-difference path is not scalable.

**20 October — invariant discrete contact rows, offline only.** Read [the construction, literature and integration boundary](discrete-contact-work.md), [audit](discrete-contact-validation.json). `solver_lab::discrete_contact` implements a VF/EE distance discrete gradient in six squared-distance invariants, using a lifted old/new metric for witness minimization. Six tests cover chain work, midpoint torque/resultant, objectivity, shrinking-motion limits, flat sliding and CCD counterexamples. Freezing endpoint barycentrics is retained as a rejected negative control: it creates tangential drag. Two exact resumed synthetic steps capture actual reactions; substituting invariant rows at fixed positions/multipliers changes positive contact work to nonpositive within roundoff, with max chain error 1.42e-16 m. This is NOT a corrected trajectory, integrator, production jitter fix or angular-momentum guarantee for backward Euler. Do not replace the geometric Jacobian in the current symmetric QP with this force row. Next: separate endpoint feasibility and discrete reactions in a coupled nonlinear solve, retaining OGC/swept checks and testing material work too. Shared fixture is in `examples/support/deforming_fixture.rs`; `--capture-reactions` and `discrete_contact_probe` reproduce the offline audit. Targeted 52 CPU tests and CPU all-target Clippy pass; editor/GPU/production unchanged.

**20 October — combined sewn self-contact and discrete contact work.** Read [the experiment and energy identity](sewn-self-contact.md), [gates](sewn-self-contact-validation.json). A 16-vertex folded/eased three-panel fixture reproduces a late moving-release stall. New opt-in `IndependentPivotBlock` finishes boundary active-set updates; the public 48-coordinate captured QP converges in two sweeps where three prior methods fail 32,768. Replaying the stalled nonlinear step now converges in 27 iterations. All four matching/eased, moving/held protocols complete with geometry and force gates, but BOTH moving protocols fail energy decay. The audit closes to 1.09e-19 J and attributes the peak rise to positive discrete contact work, not force residual. This is not a production jitter diagnosis or fix. Full-step costs remain 5.6–280 ms on only 16 vertices. Next: contact time-discretization/work consistency with momentum and release gates, plus remaining repair-QP failures; never mask this with damping/sleep/energy clamps. `--resume`, progress/iteration capture and `dense_qp_replay` isolate synthetic failures. Scalar energy queries retain `Dual<0>` arithmetic and match full-assembly traces. Forty-six targeted CPU tests and CPU all-target Clippy pass; GPU/editor/production unchanged.

**20 October — redundant contact blocks and exact Schur reuse.** Read [the method and limits](independent-contact-blocks.md) and [measurements](independent-contact-validation.json). Opt-in independent dual blocks retain every inequality and all KKT gates, removing singular-block fallbacks on the deforming two-layer fixture. A bounded, per-QP Schur cache preserves cached/uncached frame traces exactly. Moving/held release and all 18 timing repetitions pass; maximum difference from the old active-block trajectory is 2.06e-9 m. Median moving-release cost falls from 24.23 to 17.88 ms, but held release is slightly slower with caching. This is eight vertices, not a dress or realtime result. Forty-four targeted CPU tests, CPU all-target Clippy and formatting pass. Production/editor/GPU unchanged. Next: combine folds, unequal seams and self-contact, then sparse/matrix-free solving against this oracle; do not promote based on low kinetic energy or these tiny timings.

**20 October — coupled deforming VF/EE and swept-path correction.** Read [the experiment and failures](deforming-contact.md). New full moving-side Jacobians and separating-plane path certificates have derivative/objectivity/balance and tunneling/subdivision tests. Eight-vertex, two-layer cloth retains original material energies, OGC bounds and 49 eligible VF/EE pairs. No path correction falsely freezes moving release (80 unconverged steps despite low energy). Refreshed path rows leave 10 failures; accumulated rows leave three at budget 96. Accumulated correction with budget 384 passes both 180-step release protocols, using at most 157 iterations, but the hard case costs 31 ms/step and has 232,094 rank-deficient dual-block fallbacks. Do NOT promote or claim garment realtime. Next: rank-aware conditional active blocks that retain every inequality, then folds/eased seams and scalable solving. Production/GPU/editor unchanged; no dress replay.

**20 October — coupled material/sewing and hard-floor contact.** Read [the experiment](coupled-contact.md). `coupled_patch` reuses production energy factors and exact gradients with a dense Gauss–Newton metric. `dense_contact` couples all participating coordinates, with coordinate and active-block dual methods. Eight 360-step 12-vertex sewn-patch runs (matching/10%-eased seams, moving/held release) meet full force/complementarity and geometry gates. Active blocks reduce this small CPU probe from 22.6–50.2 to 1.28–2.83 ms/step, with max position difference 3.65e-9 m; not dress FPS. Eased seams retain legitimate elastic energy. Five new tests plus previous regressions pass (37 total). Production unchanged. Next: BOTH sides of deforming VF/EE self-contact, swept geometry and changing/rank-deficient contact sets, then a scalable solve checked against this dense oracle. No whole-dress validation or jitter-fix claim.

**20 October — hard-contact QP / guarded release gate.** Read [the experiment](unilateral-contact.md). An independent SPD 3D inequality QP now reports feasibility, stationarity and complementarity, retaining the full coupled metric. Six kernel tests include duplicate-force consistency and an independent dense active-set oracle. A finite-geometry working set passes sixteen 480-step planar point/rigid-wire moving/held-release runs: minimum swept clearance 1 mm, maximum analytical position error 1.733e-10 m. Three example tests cover swept paths and release. The all-linearized alternative fails all sixteen runs near feature transition; preserve these failures. This is a different hard-contact law, NOT a complete cloth backend or a production jitter fix. Next gate: coupled deforming contacts/material/seams, explicit initial feasibility and true deforming-feature clearance, before whole-dress integration. Production/GPU/editor unchanged; no new dress trajectory.

**20 October — local surface field passes plane/release, fails mesh fidelity.** Read [the results](local-surface-contact.md). `local_surface` differentiates a normalized compact plane field through sample geometry; anchored/scaled evaluation preserves planar query derivatives and handles common weight scales. Six guarded 480-step moving/held-release runs match analytical plane positions/velocities exactly, with 1 mm separation. Keep the explicit mixed-layer and concave-crease counterexamples: normal coherence alone is insufficient, empty support must not mean zero force, and a field barrier does not protect the original triangles. A read-only 225-contact dress audit (seed face + eligible edge neighbors) gives up to 1.665 mm gap error and 1.734 mm field value on the actual mesh, with unchanged production contacts/bounds. This recipe is not promoted. Next: stable patch ownership and conservative agreement with original geometry before any whole-dress force integration. No GPU, editor change or new dress trajectory.

**20 October — two-sided force trial rejected.** Read [the force and release results](two-sided-contact-trial.md). `two_sided_contact` now differentiates local-minimum factors through both feature neighborhoods, combines all four pair types with the existing mollifiers and activation, and accepts both sides. It is an independent trial, NOT full GCP. Despite positive continuous energy and decreasing post-release energy, it produces large flat-plane lateral forces and blocks/deflects pull/release. Full two-surface-patch scans with a fixed overcomplete candidate set retain the ripple. Do not promote it or tune away the evidence; preserve the negative gates. Production and GPU are unchanged. Next work needs triangulation-consistent surface aggregation and must retain OGC bounds; MLS is a research lead, not an available self-contact solution.

**20 October — feature hierarchy coverage.** Read [the snapshot audit](feature-hierarchy.md). Direct BVH queries now enumerate VF, EE, VE and VV independently with the world's original seam exclusions; do not derive lower candidates only from accepted parents. Exact-snapshot coverage rejects stale geometry/topology and reports missing lower witnesses and factor errors. Six hierarchy tests plus 25 existing contact/release tests pass. Frozen dress and prior release snapshots pass geometric handoff checks at 3/6/12 mm, with production contacts/bounds unchanged. This does NOT assemble GCP forces or run a new dress trajectory; directional factors, open two-sided cloth, quadrature and full integration remain open. Fresh hierarchy construction costs about 160 ms at the nominal radius and is research-only. Do not put it on the production step or claim a jitter fix.

**20 October — parallel contact gates.** Read [the rejected weighting and new feature kernels](parallel-contact-gates.md). Product-weighting forest nodes and links restores positivity but fails duplicate-force consistency (50% excess at equal half weights, persisting as tau tends to zero). Retain that rejection gate. Independent GCP Appendix A VE/VF/EE mollifiers now have CPU derivative/limit tests; they are NOT a full contact potential or backend. A read-only frozen-dress audit classifies 694 existing active terms (41 fractional factors), without creating the complete GCP candidate set or advancing cloth. Full directional factors, lower-dimensional coverage, two-sided cloth, quadrature and solver incidence remain mandatory before integration. Production and geometric guards are unchanged.

**20 October — graph factorization and endpoint boundary.** Read [the follow-up](forest-factor-and-boundary.md). The research kernel now factors structural components independently, retaining zero links and limiting each dense component to 128 nodes. Disconnected padding no longer disables two-node cancellation. An inactive connected extension exposed another false `-225000 N/m` curvature; the smooth wire path now selects the symmetric generalized Hessian at exact single-endpoint/interior ties using direct endpoint stationarity. Values/gradients are unchanged at the mathematical boundary. Endpoint reversal, all-vertex derivative tests and extended moving/held-release pass. Production and the original finite-distance routine remain unchanged. Double-endpoint/parallel cases, general rotated floating-point ties, VF assembly, full dress stepping and whole-step cost remain open; the standalone kernel benchmark is not an FPS claim.

**20 October — smooth forest kernel, not promoted.** Read [the results](smooth-forest-contact-results.md) and [derivation](smooth-forest-contact-proposal.md). Differentiated rooted-forest averaging removes the hard-forest cusp on the tested triangle and preserves the barrier bound on sampled dress graphs. Algebraic cancellation fixes a wrong two-edge shared-endpoint Hessian. The headless moving/held-release gate passes for small tau, but adaptive static scans expose nonzero sliding bias; large tau produces dragging spikes. The 128-node dense limit rejects some 12 mm stress graphs explicitly. This is not assembled into VBD, VF contact or GPU, and no new dress trajectory was simulated. General feature ties, parallel edges, complete high-arity incidence/halo and whole-dress quality/cost remain gates. Keep production unchanged and preserve the negative controls.

**20 October — whole-wire assembly audit.** Read [the audit and rejected graph experiment](wire-quadrature-audit.md). The frozen dress and prior pull/release endpoint pass the unmollified signed-density gate at 3 mm; 6/12 mm stress audits expose negative densities. A generic cycle fixture produces attraction. Skipping cycle subtractions restores the barrier bound but creates a measured 222.5 N force cusp when merge order changes. Neither law is installed. The subsequent [smooth forest kernel](smooth-forest-contact-proposal.md) is described above; it remains separate from the solver. Preserve all negative gates, original seam exclusions and checkpoint mollifier-reference lengths.

**20 October — local contact quadrature gate.** Read [the scope and protocol](contact-patch.md). Two-element face/wire kernels subtract the shared-feature barrier, with algebraic cancellation before AD at exact feature ties. Their isolated pull/release follows an analytical frictionless reference; the naive sums deflect the probe even while energy decreases. This is NOT assembled into the detector or production VBD, and is not a dress jitter fix. Whole-mesh positivity, ownership/exclusions and near-parallel EE treatment remain open. Keep the production law unchanged and preserve the stronger sliding/derivative gates.

**20 October — finite primitive distances.** Read [the experiment](primitive-contact.md) and [results](primitive-contact-results.md). A CPU-only law recomputes finite VF/EE distances, with a force halo that retains the original OGC movement regions. The four captured/synthetic transitions and nine early dress refreshes have zero measured refresh delta, but a two-triangle frictionless-plane test produces 79.55 N of spurious tangential force. It is not promoted; the editor law is unchanged. Preserve this stronger sliding gate and the matched dress pull/release evidence. `--primitive-distances` and `--interior-edges` are mutually exclusive research options. GCP directional/mollification machinery and IMLS were studied, not implemented.

**20 October — production contact capture.** Read [the follow-up](contact-refresh-follow-up.md). Passive VBD capture identifies a separate +0.088282 J point–face activation; the six-step replay remains byte-identical to its control. A public concave-face fixture distinguishes this from the earlier EE event. The EE experiment stays off: mixed jitter results and added CPU cost fail promotion. A trial L-BFGS variant failed the floor convergence gate and was removed from callable backends; its negative evidence is archived in ignored output. No production force law or GPU code changed.

**19 October — EE transition investigation.** Read [the diagnosis, experimental potential and headless reproduction](edge-transition.md). A public separated eight-vertex fixture reproduces endpoint rejection followed by finite-energy EE activation. The CPU-only `experimental_interior_edges` switch exercises a compact interior potential through the existing VBD solver; it defaults off and the GPU rejects it. Preserve the unchanged collision bounds and baseline. Passive VBD refresh diagnostics and previous-detection capture geometry distinguish feature churn from cache misses. This is research, not a promoted jitter fix.

**19 October — solver consistency.** Read [the derivation, scope and reproduction](solver-consistency.md) and [results](solver-consistency-results.md). The lab adds full-residual Gauss–Newton/PCG and a finite-AVBD hybrid with full target stiffness and coupled polishing. Original prototypes remain controls. Per-sweep diagnostics separate force residual, stiffness completion and contact-refresh energy changes; every-step intersection audits are opt-in. `scripts/solver-consistency.ps1` runs the fixed dress and matched pull/release, including smaller-step XPBD, on CPU. No production solver, GPU kernel or editor executable was changed.

**19 October — alternative solver laboratory.** See [scope and reproduction](solver-lab.md). `solver_lab::Backend` runs VBD, a safety-limited XPBD hybrid, or the finite-stiffness ramp branch of AVBD on the same compiled garment. The editor remains unchanged. `examples/solver_compare.rs` archives state/protocol, runs matched quiet and pull/release cases, and audits external traces. `experiments/box3d` links a pinned native Box3D checkout; its particle lattice changes the material/sewing model and lacks cloth surface contact coverage. It must never be advertised as an equivalent replacement merely because its body solver is fast. All new backends are CPU research code; `--gpu-control` explicitly selects the existing hybrid VBD control. No commit or push in this pass.

**19 October — CPU settling zoo and local-solve probes.** Read [the zoo, findings and gates](settling-zoo.md). Eight synthetic fixtures, seeded size/easing variants, continuous/cold/contact-only restarts and matched pull/release now run headlessly via `scripts/settling-zoo.ps1`. A 15% eased seam reaches force-balanced rest even after a long release; cold prediction injects a transient. Rebuilding only contacts preserves the continuous final state. Some nearly motionless floor cases instead have unbalanced forces: extending line search from 10 to 32 trials resolves these tested stalls while keeping the same energy and bounds. An unshifted-SPD probe improves sliding but is insufficient and fails some cases on its own. Both probes are **off by default**, WGSL and the installed desktop binary are unchanged. No GPU used. The final six experiment batches complete 87,600 accepted steps / 115 final intersection checks; 28 default final states match the pre-probe executable byte for byte. The dress still needs matched validation before any production change.

**19 October -- dress checkpoint and panel tools.** Read [the checkpoint/jitter evidence](dress-checkpoint-and-jitter.md) and [panel tools](panel-tools.md). The dress has a disconnected falling panel, so global speed is not its settling measure. A portable draped checkpoint preserves velocities; predictor/contact caches rebuild on reload. Matched rest and pull/release runs retain collision checks; 64 iterations and smaller substeps do not meet the combined quality/cost gate. Production physics is unchanged. Internal-line ownership now follows the clicked boundary; Measure (M), material access and paired linked mirrors X/Y are implemented. Linked geometry edits commit transactionally from either partner; topology-changing operations require unlinking first.

**19 October — directional release and headless physics lab.** The follow-up
[directional-contact change](directional-contact.md) releases all nine initial
stalls in the saved ruffled dress. Verified fixed separating half-spaces replace
only very close pairs' isotropic restrictions; residual balls and the unseen-pair
query envelope remain. VBD enables it by default; sparse directional vertices
are solved in CPU f64 in the hybrid path. No damping/sleep, material change,
seam-specific rule or collision exclusion was added. The 360-step matched
pull/hold/release replay passes final intersection checks and a separate fresh
CPU contact oracle; the oracle trajectory is byte-identical. Complete-step
mean is 19.66 ms versus 20.13 ms for the isotropic baseline on RTX 3090; this
does not establish a steady 60 Hz rate. `scripts/physics-lab.ps1` provides a
seeded CPU geometry zoo and opt-in GPU replay, with no editor window. Preserve
the current-iterate segment clipping and sparse adaptive warm start: clipping
from the old detection center erased already accepted tangential motion. The
older isotropic solver still has finite-iteration sliding/momentum limitations;
this is not a universal jitter fix. The preceding investigation below is historical.

**19 October — new ruffled dress: collapsed-triangle stalls reproduced, not fixed.** Read [the evidence and rejected trial](collapsed-triangle-stalls.md). Nine unpinned vertices are restricted by two almost rank-deficient triangles; five remain restricted even on full f64 CPU. A constrained local-Newton trial failed to release them and was reverted in source and executable. Keep production physics unchanged. Issue reports now record triangle area ratios/altitudes and compressed faces. The public two-triangle regression preserves the distinction between force feasibility and collision bounds. The pull/release harness has a production-only mode and an opt-in CPU contact oracle for GPU runs. The user's new dress is copied in ignored local evidence; do not confuse it with the previous Garment or claim that the geometry stall has been repaired.

**18 October - broader solver review and comparison plan.** Read [the primary-source landscape and proposed benchmark](solver-landscape-2026-10.md). Keep VBD/OGC as the baseline; distinguish matched-model XPBD/compliant-ALM experiments from complete-engine Newton/PPF comparisons. Planar-DAT, multilevel solving, Disney material work and Catto's rigid-body techniques have separate scopes and limitations. Plan includes the future ruffled dress, existing Garment, public fixtures, matched pull/release, full physical-time cost and sequential timing followed by synchronized playback. Documentation only: no simulations, GPU use, backend activation, executable replacement, commit or push. Owner is rendering; coordinate any later GPU workload.

**18 October - coupled seam refinement evaluated, kept off.** Read [the method, rejected variants and reproduction](seam-block-refinement.md). The research API `set_seam_block_sweeps` builds components from sewing quadrature, never names or private-file indices. The retained candidate couples sewing and membrane search curvature while checking the full unchanged objective and original OGC balls. Matched rest and pull/hold/release runs preserve collision checks but fail the combined jitter/performance gate; do not enable it in the editor. A 64-iteration comparison reduces the final release motion metric but is too slow and is not a convergence certificate. Current prediction, damping and normal trajectories remain unchanged; no executable replacement, commit or push. Private traces stay ignored.

**18 October — CPU edge-contact SIMD and motion diagnosis.** Read [scope and measurements](cpu-contacts-and-jitter.md). Runtime AVX batches four edge pairs in f64, with the scalar oracle and portable fallback; current distances, feasible regions, canonical contacts and original OGC balls are preserved. Two 361-state CPU replays of the saved Garment match all contacts/bounds bitwise and reduce full CPU detection by 9.8–10.6%; this is not a hybrid full-step/GPU FPS measurement. The offline `contact_motion_probe` and `audit_vertex_forces` localize highpass motion around `seam_5` (90/80 mm easing), including an oscillating endpoint with no active contact and millimetre-scale fresh bounds. This supports investigating coupled seam/material convergence, but does not prove a cause or fix jitter. Keep prediction/damping unchanged. The scalar/SIMD pull/hold/release regression uses the same controls and compares the whole trajectory. Private captures remain ignored; no GPU run, desktop replacement, commit or push.

**16 October — Box3D / Roblox / contact stability research.** Read [the source review and experiment order](contact-stability-research.md). Box3D's substeps, contact push/relaxation, accumulated impulses and feature-matched warm starts were checked at a pinned revision. AVBD is the likely Roblox reference; its public 3D sample has serial solving and a quadratic broadphase, not the million-object GPU implementation. Planar-DAT (2026) is relevant to directional restriction/sliding but does not establish finite-iteration energy conservation. GCP, PAA and JGS2 address distinct model/convergence issues; read scopes and limitations are recorded. Prioritize diagnostics and coupled seam solving with unchanged laws, then a compliant ALM comparison; keep directional contact bounds a separate validated experiment. Documentation only, no GPU, simulation, physics change, commit or push.

**16 October — CPU energy audit and pull/release research.** No GPU use or production physics changes: owner rendering. Read [energy accounting and evidence](energy-and-release.md). `vbd/audit.rs` exposes opt-in read-only f64 energy components and a backward-Euler balance; it is not called from steps/workers. `energy_probe` scripts 40-vertex unequal sewing through settle/pull/hold/release, or replays existing states on CPU using an independent detector. Fixed-contact remainder, final residual work, control changes and contact-refresh potential changes are separate; algebraic closure is not a convergence certificate. The saved Garment has energy rises on 108/300 post-warm-up steps but a net decrease, not proof of perpetual oscillation. The two-mass research script eliminates scalar-sweep energy rises with an exact coupled solve of unchanged laws. This supports investigating coupled seam modes; no cloth block solver/damping fix was enabled. Three audit tests, four VBD tests and CPU all-target Clippy pass. Keep the earlier rejected prediction guard removed. Actual GPU pull/release and realtime validation remain pending authorization.

**16 October — jitter correction reverted after user testing.** The owner reported impaired sliding, sticking and stress releasing in jerks despite a lower oscillation metric. Removed the complete-objective prediction rejection on CPU/GPU, its component graph, reduction dispatches/metadata and the accompanying exact-unchanged-candidate shortcut. Prior adaptive initialization, local line search, contact safeguards and earlier performance work remain. `motion.rs` and its UI/report integration remain passive. Do not restore the rejected guard merely because its settled RMS improved: release after dragging and smooth relaxation must be acceptance criteria. See [the experiment and rollback](settled-jitter.md); the old performance evidence is explicitly historical and rejected. Jitter remains unresolved. Private geometry stays ignored. No commit or push.

**16 October — draped garment realtime.** Read [the pass and measurement caveats](draped-realtime.md) and [evidence](draped-realtime-validation.json). Three final native samples from the private garment at 30/60 s deliver 60.59, 60.59 and 60.85 physics steps/s at ~60 rendering FPS. The 1,800-step comparison from 30 to 60 s improves mean step 18.87 → 14.76 ms (P95 27.43 → 17.60), with bitwise-identical final positions/velocities/time. Keep compact contact incidence, lossless canonical keys with large-ID fallback, eight-byte GPU candidate records with overflow retries, the equivalent scalar line-search energy, reusable CPU staging and the same-order coloring. Sparse f64 scheduling must preserve every sequential energy dependency. `gpu_profile` exposes packing/encoding/wait/post/cleanup; step timing now includes temporary destruction. CLI logging is buffered, so old/new CLI wall differences include that separate saving. The collision oracle agrees for 120 + 120 draped steps, the fresh final CPU probe passes and six GPU regressions pass. No reduction of mesh, iterations, dt or collision bounds. P95 still exceeds one frame; this is measured realtime throughput, not a universal hard-deadline guarantee. No commit or push in this pass.

**16 October — GPU contact search.** Read [the implementation and remaining limit](gpu-contact-search.md) and [measurements](gpu-contact-validation.json). The hybrid backend now refits and queries the moving BVHs on GPU, with conservative projection filters, resident fixed geometry/local exclusion lists and complete retries on output overflow. The CPU still computes exact f64 closest features, feasible regions and original OGC movement balls. Static VBD incidence is resident; readbacks wait for their own submission. The final 1,800-step garment trajectory exactly matches the prior CPU-contact baseline. A consecutive 240-step comparison changes mean full step from 35.22 to 16.22 ms; the long run averages 17.93 ms (P95 22.53). **60 physics steps/s is still not sustained:** final native measurements deliver 54.03 initially and 45.45 after draping, despite ~60 rendering FPS. There are no CPU pair-cache rebuilds on the accelerated path, but GPU waits and precise CPU contact processing remain significant. `--cpu-contact-filter` restores the full CPU detector; `--check-gpu-contacts` checks exact contact/bound equality every step and is diagnostic, not a benchmark. No collision, mesh or iteration reduction; no commit or push in this pass.

**16 October — simulation continuity, cache spikes and cursor sewing.** Read [realtime-follow-up.md](realtime-follow-up.md) and [measurements](realtime-validation.json). The updated private garment stopped after 241 steps at the old global 2 µm cutoff; precision-partitioned dispatches now complete 1,800 steps and pass a fresh CPU intersection/separation check. Keep the original collision balls, f64 sparse work and local seam exclusions. The temporal cache stores BVH leaf pairs; resident static GPU terms and optional fixed-32 subgroup reductions reduce other costs. Repeated 240-step trajectories match the baseline exactly; cache rebuilds drop from ~25–31 ms to ~5 ms. **The private garment still misses 60 physics steps/s:** native measurement is 32.1, versus 60.4 for the reference T-shirt and 58.9 for the dress. No resolution/iteration reduction. The workspace now reports actual steps/s and visible solver failures. Cursor sewing supports click confirmation, easing/direction, seam selection/deletion; the 2D toolbar exposes box/lasso and point feedback in both views. Five opt-in GPU tests and the 21/23/55-action native scenarios pass. No commit or push in this pass.

**16 October — GPU precision stall.** Read [precision-stall.md](precision-stall.md). Tiny OGC balls can lose nearly all available movement to the f32 packing margin. The hybrid solver now retains those vertices in f64 and performs sparse, energy-checked local minimizations within the original balls. `vbd/local_step.rs` is shared with CPU VBD; do not replace this with an unconditional push or remove contact exclusions to free a vertex. `precision_vertices` / `precision_ms` expose the extra work. The candidate cache uses a two-radius motion budget with a matching conservative search envelope. It preserves the trajectory, reduces reconstruction frequency and increases tail spikes. 136 CPU tests and four opt-in GPU tests pass. The private capture remains under ignored output paths; the GPU regression uses an independent synthetic patch.

**16 October — issue capture and quick tools.** Read [issue-capture-and-quick-tools.md](issue-capture-and-quick-tools.md). Q opens cursor-local drafting/mirror/boolean actions; viewport sewing controls share the inspector draft (F direction, E easing, Shift+wheel reversal). Ellipse and sector tools use the existing shape transactions. D pauses for visible-face marking and portable local evidence export. Marks never enter physics or persist as mesh indices; topology changes invalidate them. No automatic notification or simulation repair. Current validation results are in the linked guide.

**16 October — documents and sewing.** Read [documents-and-sewing.md](documents-and-sewing.md). Native document dialogs, dirty state, portable avatar assets and recovery; partial ranges in 2D/3D; ordered 1:N/M:N seam transactions, numeric editing, directional handles, deletion and undo. New optional fields preserve legacy loading; old readers reject files using extensions. Do not flatten chains to unrelated seams or reconstruct rest coordinates from draped geometry. README is now a concise English product/development overview. The 55-action native authoring scenario passes, including partial/M:N sewing and real motion; a three-step GPU gradient check also passes. Read [validation](document-sewing-validation.json) and [native workspace notes](workspace-ui.md#native-verification--16-october). Final CPU/Clippy results are recorded in the document guide. GPU use is authorized for this pass only.

**15 October — essential authoring toolkit research.** Read [essential-authoring-tools.md](essential-authoring-tools.md) for the official-manual comparison, audited gaps and concrete acceptance cases. Prioritize usable document lifecycle and editable partial/multi-edge sewing, then pins/freeze, arrangement, measurement/organization, offsets/cuts and linked symmetry. Model seam ranges/notches, grain and pins are not complete UI features. This pass changes documentation only; existing uncommitted implementation work is preserved, with no GPU use, commit or push.

**15 October — workspace UI pass.** Read [workspace-ui.md](workspace-ui.md) before changing pane layout or rendering. Compact vertical tool rail; resizable/focusable 3D and 2D panes; Piece/Fabric/Simulation inspector tabs; persistent viewport display settings. 4× MSAA with capability fallback, gradient/solid backgrounds and procedural ground/grid/contact-style shadow are implemented; native GPU validation is still pending. CPU checks only, no app launch or running executable replacement. New code/UI/docs are English. The authoring smoke now opens the Fabric tab. No solver or project format changes.

**15 October — radial tools and CPU research.** `atelier/radial.rs` adds right-click tool switching; `selection.rs` provides 2D panel/point marquee, group layout dragging and clipboard adapters. `authoring/clipboard.rs` copies semantic panels/materials/internal seams transactionally with fresh IDs and preserved compatible drape. Read [controls and limits](authoring.md#fast-tool-switching-box-selection-and-clipboard). The physics cost changes prune distant cached pairs using current AABBs and reuse contact incidence for deterministic coloring. Read [research assessment](research-2026-10-15.md) and [validation](cpu-research-validation.md). **No GPU run or native window launched:** owner rendering in Unreal. Custom montage unavailable; jitter remains unconfirmed/unresolved. AVBD and the other reviewed alternative methods remain unimplemented.

**15 October — Firefly integration.** Numeric points/splits/targets, snapping, camera navigation, English light/dark UI and CI adapted from FireflyTheReal / julienfoss, through `b2cb17f`, on top of our mirrors/booleans/internal sewing. Read [integration scope, fixes and credit](firefly-integration.md). Physics is unchanged; no GPU run. Earlier UI labels and plans below are historical.

**15 October — CPU pattern drafting.** Numeric shapes, independent X/Y mirrors and ±X/±Y copies, booleans with holes/islands, internal Bézier paths sewable in 2D/3D and eased ruffle strips. Read [drafting-tools.md](drafting-tools.md) for UI, optional `holes`/`lines`, tests and limitations. The solver is unchanged; internal paths constrain the CDT and use existing sewing. Booleans reject reference loss; mirrors migrate seam orientation. CPU and compilation only, no workspace launch or GPU test. The Web menu references Teagan/Titan/Jett; FreeSewing/SVG import remains unimplemented. Following paragraphs are historical.

Remade submission: [PR #49](https://github.com/replicraft/remade/pull/49), opened 15 October 2026 from `erythrofr/remade:catalog/clothcraft`. The local catalog validates (`uv run --locked --project scripts python scripts/validate_catalog.py`); directory publication still requires maintainer review/merge. The working clone is ignored under `output/remade-submission/`; only the ClothCraft entry and removal of the corresponding commercial-app request are proposed. ClothCraft has published the MIT license since `a29b85f`.

For a new GPU workload, follow authorization in the current request. Read [AGENTS.md](../AGENTS.md), [architecture](architecture.md), [OGC/VBD](ogc.md), then [meshing](meshing.md). License/submission notes below describe the preceding 15 October pass.

**15 October — Remade preparation and MIT license.** The owner explicitly chose MIT. `LICENSE` and Cargo metadata carry it; README, AI entry point, icon provenance and English contribution guide agree. MakeHuman assets remain CC0. README states the 3D garment-authoring behavioral target and lack of native compatibility/verified parity; available formats and solvers are unchanged. Remade submission targets `status: alpha`, `compatibility: targeting`, category `creative`, Rust, Windows only. A proposed PR is not an accepted catalog entry.

**Earlier pass — identity and manual-based roadmap.** The original ram icon is `assets/branding/clothcraft-icon.png`; visual sources and full prompts are in [its provenance](../assets/branding/README.md). The workspace embeds it through `include_bytes!` as the eframe window icon; README displayed it at that time. It is not yet a Windows executable/installer icon resource. Nine additional public garment-manual articles were actually read and summarized in [manual-study.md](manual-study.md#authoring-backlog-review-2026-10-14). The [roadmap](../ROADMAP.md#3-concrete-authoring-backlog-from-the-manual-study) supplies task IDs, dependencies and criteria for portable saving, dimensions/splits, partial sewing, arrangement points, pins, symmetry, internal lines, sewing chains and folds. Those tasks were planned, not implemented by that pass.

**Earlier pass — workspace clarity and cost.** Read [workspace-polish.md](workspace-polish.md) for measurements, commands and limitations. Visible selection reuses the avatar's static BVH; the 2D board uses indexed vertices and boundary projection reuses the camera matrix. Physics and resolution remain identical. `atelier/workspace.rs` owns style/piece browsing; `atelier/seam_links.rs` shows colored correspondences in both views. `CompiledSeam::guides` is a transient display cache, derived with the same trimming/reversal/notches as sewing; do not turn it into persistent indices or physical yarns. Three background links, nine for the active pair, bounded tessellation. **Simulation** contains single-step and flat-arrangement reset. English README, [ordered roadmap](../ROADMAP.md) and [input/output contracts](interoperability.md) state remaining gaps. Actually inspected garment-workspace screenshots are summarized in [manual-study.md](manual-study.md).

**Earlier pass — panel rotation.** **Edit** exposes a round rotation handle on the 2D board; **Move 3D (G)** and **Rotate 3D (R)** are directly accessible. Shift snaps to 15° increments. X/Y/Z rings also work edge-on; numeric rotations and gizmos share a central pivot. 3D placement flattens the selected piece while preserving other drapes. Optional `layout_rotation_degrees` is independent of physics, like `layout_2d`; zero is omitted to preserve historical cache signatures. Bézier handles use the inverse board transform; local-origin changes compensate rotation. Read [gestures, contract and validation](authoring.md). Do not promise intersection prevention during placement.

**Earlier physics pass — [contact jitter](jitter.md).** Nearby terms remain through `rq` even with zero energy; activation remains at `r`. This prevents a one-step-delayed repulsion. GPU translated coordinates and position differences reduce f32 errors. Preserve dormant-term coloring and original bounds. `contact_terms` distinguishes retained terms from active contacts. Shoulder oscillation P95: −88% on T-shirt, −85% on apron; some spikes remain. 78 CPU tests, three opt-in GPU tests and native grabbing pass. T-shirt: about 60 frames/s and 60 steps/s; apron: about 60 frames/s but 50 steps/s (0.836×), missing the realtime gate. `examples/motion_probe.rs` and `scripts/analyze-motion.py` compare trajectories independently of rendering. Values below describe preceding passes.

## Initial publication and editing

Read the [AI entry point](../AI_START_HERE.md), [roadmap](../ROADMAP.md), [authoring guide](authoring.md) and [manual study](manual-study.md). The editor introduced one shared 2D board: Bézier pen, rectangle, editable points/handles, piece layout, boundary sewing from 2D/3D, then gizmo placement. `board.rs` owns 2D interactions, `edges_3d.rs` visible 3D selection, `garment/curves.rs` curve subdivision. CPU commands validate the document before replacement; the worker ignores old generations. Industrial formats and a common backend contract remain to be built.

Prioritize [artificial-stretch correction and seam deletion](adaptive-initialization.md). [Fabric/performance validation](perf-fabrics-validation.md) predates that correction and used eight iterations; the default is now 16. The [immobile-panel fix](apron-validation.md), [board validation](board-validation.md) and [first-publication validation](publication-validation.md) are historical. `serde_json/float_roundtrip` is needed to reproduce the exact mesh after saving. 2D layout changes neither rest UVs nor 3D state. Physical edits rebuild caches, but `Edit::state_after` retains positions/velocities for panels compatible by ID and local topology, including mass changes; only new, remeshed or moved panels restart from arrangement.

Conservative inertial prediction was missing on GPU: a free rectangle fell far too slowly. Adding full-gravity prediction then exposed artificial elasticity at limited iteration budgets. **Do not return to either version:** `vbd/prediction.rs` uses adaptive VBD initialization §3.7 with damping correction, still within OGC bounds. The inertial target retains full gravity. Opt-in GPU tests check analytical falling, topology growth and five seconds of suspended cloth. The two pink boundaries remain a preview: the historical **Sew and simulate** action committed the relationship before starting the worker. The seam list is accessible in all modes; selecting a sewn boundary exposes **Delete seam** or Delete, with Ctrl+Z and preserved drape. The newer confirmation workflow is documented at the top of this file.

**Quality/performance of that earlier pass:** 76 CPU tests, two opt-in GPU tests and 37 native actions pass. On a fresh 25 mm T-shirt after four seconds, the old eight-iteration version left 362.51 mm seam gap and 51.61% stretch P95. Adaptive initialization alone reduces these to 2.18 mm / 8.35%; the new 16-iteration default gives 2.61 mm / 4.79%. After ten seconds: 2.19 mm / 4.48%, then about 60 frames/s and 60 physical steps/s on RTX 3090. The apron remains at 52.36 steps/s (0.873×) with significant local deformation: neither realtime nor final quality gates pass. Read [protocol, measurements and limits](adaptive-initialization.md). BVH traversal gains in [the previous pass](perf-fabrics-validation.md) remain historical. CPU detection still dominated at that stage; preserve both free-fall **and** supported-cloth regressions.

**Materials:** `src/fabrics.rs` supplies nine presets and conversion between extension under 5 N / 5 cm and membrane coefficient. `authoring::Command::Fabric` handles transactional assignment; `atelier/fabrics_ui.rs` exposes surface density, garment mass, warp/weft stretch, thickness and stiffnesses. Editing one piece detaches a shared material. Mechanical values are estimates; only referenced masses/thicknesses derive from specimens or supplier specifications. Read [sources/limits](fabrics.md), then [performance research](performance-research.md). AVBD and Fabric-101 models were not implemented by this historical pass; later AVBD-related lab work remains distinct from editor backends.

Editing tasks identified at that stage included numeric point movement, dedicated hole editing, offsets, partial sewing, multiple selection, portable saving and initial-intersection feedback. Numeric primitives, boolean holes and internal paths were available in the drafting pass above. Several other items have since been implemented; use the current [authoring guide](authoring.md) and [roadmap](../ROADMAP.md), not this historical list, to choose new work.

## Turbo pass

Read [the historical Turbo measurements](turbo-perf.md) and [the current GPU contact search](gpu-contact-search.md). The CPU backend/fallback retains the conservative temporal cache. The hybrid backend refits and queries BVHs on GPU, then recomputes exact f64 contacts and movement balls on CPU every step. `contact_profile` separates these costs; `detection_ms` also includes coloring. The GPU uses a cooperative workgroup per vertex and resident static terms/incidence. The native worker runs independently of rendering, with one pending result and a real-window `--ui-perf-smoke` measurement. `scripts/turbo-perf.ps1 -UiPerf` explicitly uses the GPU.

## Current execution path

- `cloth-fit` defaults to VBD + OGC. Without `--gpu-sim`, the CLI stays f64 CPU; the workspace uses the hybrid GPU backend on a worker while the interface remains responsive.
- `--reference` retains Newton/PCG and historical vertex/avatar contact. `first-fit.md` and `first-fit-results.json` are historical, before OGC and wider patterns.
- `ogc/` implements feasible regions, reciprocal VF, EE, self-contact, quadratic/logarithmic activation and conservative bounds. `vbd.rs` uses the same FEM/sewing energies as the reference.
- `gpu_vbd.rs` + `vbd.wgsl` compute VBD forces/local updates on GPU. `gpu_vbd/contact_bvh.wgsl` refits/queries BVHs; exact contact geometry, movement bounds, coloring and dynamic packing remain CPU work. No AVBD, PD, IPC or MAS editor backend is available. Research adapters are described separately above.
- `atelier.rs`: 3D on the left, unified 2D board and contextual inspector on the right; examples in the top menu. Left-button grab, right-button orbit, middle-button pan, Space to play/pause. Attachments are energy terms, not forced displacements that bypass contacts. Current Grab brush settings are described in [editor basics](editor-basics.md).
- `render.rs`: GPU-resident avatar, camera matrix applied in WGSL, interpolated normals. Rendering and simulation have distinct measurements.
- T-shirt/dress patterns were widened. Initial arrangement uses separated planes in front/behind the mannequin, without per-vertex warping that could introduce intersections between vertices. OGC rejects old intersecting scenes; rebuild an arrangement.
- Templates v1/v2, 2D rest geometry in metres, per-panel oriented materials, constrained Delaunay and exports are preserved. CC0 MakeHuman mannequin: 1.75 m / 26,756 triangles.

## Reproduce

```powershell
.\scripts\check-cpu.ps1
.\scripts\start-atelier.ps1
.\scripts\ogc-benchmark.ps1 -Gpu -Steps 360 -MeshMm 30
```

Numerical GPU validation is explicit: `cloth-fit --gpu-sim --check-gpu-gradients` compares f32 energies/gradients with f64 AD before every step; it is not a performance measurement. `--gpu-benchmark` measures rendering only; `--gpu-sim` runs hybrid physics. The CLI exposes `--dt` and `--iterations`.

Read [OGC contracts](ogc.md) before changing the solver. Full historical reports are under `output/ogc-gpu/`; retained measurements are in [OGC validation](ogc-validation.md). A `--steps 0` screenshot of a saved project shows the saved state, not necessarily a fresh arrangement.

## Remaining priorities and historical context

1. Reduce exact f64 contact processing and synchronization costs while preserving movement restrictions. GPU BVH refit/query and conservative rejection have explicit overflow retries; precise geometry/incidence still require CPU work. Native 60 physical steps/s is not established across all dense garments and full trajectories. Do not describe this as a fully GPU solver.
2. Allocations/material caches are reused, and cooperative workgroups improved occupancy. Avoid full per-step transfers and validate dense/animated scenes. `gpu_compute_ms` excludes CPU work and transfers.
3. Isotropic bounds restrict sliding. The hybrid backend refreshes contacts inside a step only after the body moved (since 21 November 2026, see the section at the top); with a still body it detects once per step. The later sparse directional extension is documented above and in [directional contact](directional-contact.md). Further GPU refresh/directional changes need separate validation.
4. Seams remain finite penalties. Exclusions are local to sewn correspondences, with no guarantee for those pairs. Investigate sewn topology or augmented coupling to close seams without degenerating triangles.
5. Friction, animated avatars, multilayer thickness and calibrated materials remain absent. OGC forces are per pair and their calibration depends on resolution.
6. Preserve physical tests: finite differences, action/reaction, objectivity, internal C2 join, VF/EE crossing, accumulated bounds, invalid initial state, pins and mouse grabbing. Intersection diagnostics use floating-point tolerances, not exact predicates.

## Publication

Initial publication repository: `git@github.com:erythrofr/ClothCraft.git`, branch `main`. `output/` and `target/` are ignored. The owner selected MIT; see `LICENSE`. No OGC/IPC Toolkit author code was incorporated; sources are cited in `ogc.md`. Spade remains pinned in Cargo; MakeHuman provenance is under `assets/makehuman/`. CPU CI is configured in `.github/workflows/cpu.yml`; inspect its GitHub status rather than assuming success.
