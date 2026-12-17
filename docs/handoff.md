# Repository handoff

## v0.2.9 Track A fix 3 (`fix3`): exhaustive archived-seam partner audit (`M-1`), `L-1` cut-limit audit isolation, and known-limit docs (`t3/v029-trackA-fix`) — 17 December 2026

Closed `M-1`, `L-1`, and the `L-2`/`L-3` documentation items from `review-v029-trackA-fix2-carbon.md` on `t3/v029-trackA-fix` on top of `d0cfdbd` (one commit per item, with pre-fix failing tests verified on each parent commit; CPU-only verification):

- **1. `M-1` partner boundary-changing commands & linked mirror synchronization (`src/authoring.rs`, `src/authoring/geometry.rs`, `src/authoring/topology.rs`, `tests/authoring.rs`):**
  - Added `panel_and_mirror_partners` and `prune_archived_boundaries` in `src/authoring.rs` so boundary-changing partner edits prune archived crossing seams (and all five per-seam maps) on changed boundaries of both the edited piece and any synchronized `mirror_links` twin while preserving archived seams on untouched boundaries.
  - Wired `Command::Boolean` (prunes `a`, and also `b` when `!keep_tool`; keeps `b` when `keep_tool: true`), `Command::SplitLine`, `Command::TrimLine` (all three return paths), `Command::ExtendLine`, `Command::CleanUpPoints` (both removed/merged contour edges and cleaned internal lines), and `Command::ConvertToInternalShape` (hole rim edges), and upgraded `Command::RemoveLine` and `Command::ConvertToHole` to prune across linked mirror partners too.
- **2. Exhaustive `authoring::Command` archived-seam matrix & newly uncovered commands (`src/authoring.rs`, `tests/authoring.rs`):**
  - Added `fix3_exhaustive_command_archived_seam_matrix` with a zero-wildcard `match` over every `authoring::Command` variant declaring an explicit `ArchivedSeamPolicy` and rationale, paired with end-to-end `ArchivePanels -> Command -> RestoreArchived -> History::undo -> History::redo` execution across all boundary/panel-mutating, rewriting, and removing commands.
  - Building the exhaustive matrix uncovered two additional gaps, both fixed and tested in this commit (including linked mirror propagation): `Command::OptimizeCurvePoints` (merges smooth curved outline spans and refits curved internal lines) and `Command::Shape` when a replacement `PolygonPattern` drops an internal line or hole.
- **3. `L-1` independent runtime cut-limit diagnostics (`src/garment/seam/ownership.rs`, `tests/sewing_audit.rs`):**
  - Updated `validate_ownership` so the runtime zipper/tear `MAX_CUTS_PER_EDGE = 4096` check no longer short-circuits whenever `report.boundary_conflicts` is non-empty; instead it isolates already-conflicting seams (`conflicted_seam_indices`) and `locally_capped_positions`, so independent seams' runtime cut-budget overflows (and suppressed-seam reactivation warnings in `audit::report`) are still reported per seam without contamination.
- **4. Documentation updates & declared known limits (`docs/handoff.md`, `docs/documents-and-sewing.md`, `docs/sewing-audit.md`):**
  - Corrected the archived-seam partner-command descriptions in `docs/handoff.md` and `docs/documents-and-sewing.md` to match the full exhaustive `Command` policy.
  - **Known limit (`L-2`, no code change):** The local per-boundary pre-filter (`> 8` seams on one boundary, `>= 10` layers) checks `1e-12` parameter span before `10 µm` physical sliver merging (`compile` and `audit` agree).
  - **Known limit (`L-3`, no code change):** Non-ambiguous 2-point `<= 1e-6` weld split pairs from two distinct seams have order-invariant topology while using the first seam's parameter coordinate within `<= 1e-6` to preserve bit-identity on existing garments.

## v0.2.9 Track A fix 2 (`fix2`): continuous 8-layer cap, cut-budget parity, archived partner safety, weld equivalence, inactive cycle audit, and review lows (`t3/v029-trackA-fix`) — 17 December 2026

Closed all six Track A `fix2` items on `t3/v029-trackA-fix` on top of `146667c` (one commit per item, with pre-fix failing tests verified on each parent commit; CPU-only verification):

- **1. Continuous 8-layer cap (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs`, `tests/multilayer_seams.rs` — `H01`–`H05`):**
  - Exported `non_sliver_qualifying_subs` as `pub(crate)` and extended it to merge contiguous qualifying sub-interval runs across shared mesh vertices (sorted by canonical `EdgeCanonKey` for panel-order-independent summation) as well as within each canonical mesh edge.
  - Updated Rule 3 in `validate_ownership` to measure contiguous `distinct_layers.len() > MAX_LAYERS_PER_POINT` stretches whole across notches, zippers, tears, abutting sub-seams, multi-hop chains/trees, M:N `b_tail` joints, and shared mesh vertices before applying the `<= 10 µm` sliver exemption, naming the offending seams in both local and global over-cap refusals while keeping `<= 8`-layer stacks and genuine standalone `<= 10 µm` 9-layer transition slivers bit-identical.
- **2. Cut-budget overflow parity (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs`, `src/garment/seam/audit.rs`, `src/garment/template.rs`, `tests/multilayer_seams.rs` — `H06`–`H10`):**
  - Added `until` and `torn` to `OwnershipSeam` and added a runtime cut-budget parity pass in `validate_ownership` (shared by `compile()` and `audit::report()`, including per-seam and per-deactivated-panel reactivation trials) alongside an explicit `overflow_error` field on `ExclusionsAndWelding` checked by `compile()`, eliminating all silent loss of multi-layer protection when partial zippers or tears push cuts past `MAX_CUTS_PER_EDGE = 4096`.
  - Added shared `format_cut_overflow_error` so `compile()` and `audit::report()` emit the exact same clear refusal naming `4096` and all participating seams (without falsely blaming a seam cycle on acyclic chains), while preserving exact `4,096`-cut stacks (`4,093` notches + partial zipper, `4,094` notches without zipper) identically.
- **3. Archived panel ID reservation & pre-`fix2` legacy safety (`src/garment/template.rs`, `src/authoring.rs`, `src/authoring/clipboard.rs`, `src/authoring/geometry.rs`, `src/authoring/topology.rs`, `src/pattern_import.rs`, `src/garment/dxf_aama/template.rs`, `src/garment/svg_import.rs`, `tests/authoring.rs` — `H11`–`H16`):**
  - Added `GarmentTemplate::reserved_panel_ids()` and `panel_id_in_use()` covering active panels plus every `template.archive` entry's `ids`, `pieces`, and crossing-seam partner IDs, and wired all authoring panel allocators (`Duplicate`, `Paste`, `Mirror` copy, `LinkedMirror`, `Polygon`, `Primitive`, `Freehand`, `Ruffle`, `Spiral`, `CloneShapeAsPanel`, `CutAndSew`, `Boolean`) and all three importers (ASCII DXF, SVG, DXF-AAMA) to skip reserved IDs.
  - Updated `Command::RestoreArchived` to validate referenced boundaries and trial-compile each restored crossing seam before attaching it, dropping incompatible stale crossing seams (and their five per-seam maps) cleanly so pre-`fix2` documents where a deleted partner's ID was already reused never permanently trap archived pieces (note: a pre-`fix2` reused ID whose boundary still matches and compiles cleanly cannot be distinguished from the original partner without a schema change).
- **4. Mirroring and in-place edits of a surviving partner while archived (`src/authoring/geometry.rs`, `src/authoring.rs`, `src/authoring/topology.rs`, `tests/authoring.rs` — `H17`–`H22`):**
  - Updated `geometry::mirror` to rewrite `t.archive[*].seams` in lockstep with `t.seams` (reversing outer and hole `BoundaryRef`s while leaving internal lines unflipped, covering straight/curved X/Y mirrors, M:N `a_tail`/`b_tail`, double-mirror involution, linked-mirror unlink+mirror, JSON/`.fcraft` reload, and Undo/Redo; v1 rectangular `Mirror` continues to fail atomically without mutating `panels` or `archive`).
  - Added `prune_archived_seams` on an initial set of surviving-partner boundary-rewriting and boundary-destroying edits (`SplitBoundary`, `RemovePoint`, `DartCutSew`, `CutAndSew`, `SlashSpread`, `RemoveLine`, `ConvertToHole`, `Unfold`, `ReplaceOutline`, and dissolved edges in `MergeAlongSeam` while remapping surviving `b_id` references onto `a_id`); `fix3` above completed the remaining partner commands (`Boolean`, `SplitLine`, `TrimLine`, `ExtendLine`, `CleanUpPoints`, `ConvertToInternalShape`, `OptimizeCurvePoints`, and interior line/hole drops in `Shape`), linked-mirror partner pruning, and an exhaustive `authoring::Command` policy test so `RestoreArchived` never fails or silently reattaches to a half-edge or renumbered boundary.
- **5. Weld equivalence across split torn seams and `SNAP = 1e-6` split clusters (`src/garment/seam.rs`, `src/weld.rs`, `tests/weld.rs` — `H23`–`H27`):**
  - (5a) Updated `CompiledSeam::compile_until_ref` so seams with `seam_tears` drop isolated torn endpoints not adjacent to any closed interval (and check left/right intervals separately at M:N chain joints), keeping untorn seams on the exact unchanged fast path while eliminating welded-shut tears and degree-4 bow-tie pinches on split and 2-layer torn seams.
  - (5b) Updated `weld::weld` to pre-scan interior split clusters per edge and use `EXACT_SNAP = 1e-12` only inside ambiguous `<= SNAP` clusters (diameter `> 1e-6` or distinct points of one seam within `1e-6`) and nearest-match lookup in `Welded::vertex_at`, making split vertex creation invariant under seam order, panel order, and A/B side flips while keeping every ordinary edge on the exact bit-identical `SNAP = 1e-6` path.
- **6. Hypothetical inactive-cycle audit warning & `review-v029-trackA-fix-opus.md` lows `L-1`–`L-5` (`src/garment/seam/audit.rs`, `docs/{handoff.md,sewing-audit.md,fcraft.md,documents-and-sewing.md,architecture.md}`, `tests/sewing_audit.rs` — `H28`–`H30`):**
  - Separated hypothetical cycles closed only during suppressed-seam or deactivated-panel reactivation trials in `audit::report` under distinct warning code `inactive_redundant_seam_cycle` (naming the suppressed seam or deactivated panel), so active `redundant_seam_cycle` warnings never diverge from an acyclic active graph (`H30c`'s 100%-torn active seam retains the existing `audit::report` static advisory asserted by `tests/multilayer_seams.rs:1884-1896`).
  - Addressed `L-1`–`L-5` and documented `v0.2.8` (`6742fd2`) archived-assembly behavior:
    - **L-1:** Documented in `docs/fcraft.md`, `docs/documents-and-sewing.md`, and below that saving non-empty archived crossing-seam maps on `ArchivedPieces` is refused by unreleased pre-fix dev builds with `"unknown field"` under the pre-release `.fcraft` convention, while pre-fix files keep loading and empty maps serialize identically.
    - **L-2:** Documented in `docs/sewing-audit.md`, `docs/architecture.md`, and below that `CO_REFINE_SNAP_LIMIT_M = CO_REFINE_SNAP_M + 1e-12` (`10 µm + 1 pm` window) applies to `snap_alpha_for`, the `co_refine_1d` cycle stop, and `component_has_shifted_self_cycle` (including composite multi-cycle accumulated displacements within `1 pm` above `10 µm`), while non-sliver width checks and `eps_alpha` remain at `10 µm`.
    - **L-3:** Corrected the Track A fix 1 B1 test-coverage summary below to match the actual tested shift list (`[1, 4, 9, 10, 11, 100]` µm with `10.1 µm` translation), permutation grids (`16 × 24` panel/seam + `24 × 24` at masks `0`/`15`), constructions (`inactive_seams`; curved/eased in H16), and `EPS = 1e-12` side-swap tolerance.
    - **L-4:** Documented in `docs/documents-and-sewing.md` and below that `CutAndSew` and `SlashSpread` refuse any crossing seam with an entry in `seam_tears` or `seam_zippers` (matching `DartCutSew`, including trivially splittable `closed == 0`/`1` or one-half tears; non-crossing entries are untouched).
    - **L-5:** Declared all `PatternClipboard::{capture, restore/carry_settings}` callers (`Command::Paste`, `ArchivePanels`/`RestoreArchived`, `"Add garment"` in `atelier/garment_files.rs`, agent add-garment in `agent_build.rs`, and UI Copy in `atelier/selection.rs`) and documented that restoring archived assemblies saved by `v0.2.8` (`6742fd2`) now honors the internal `inactive_seams`, `seam_tears`, and `seam_strengths` that `v0.2.8` already captured in `ArchivedPieces.pieces` (not reverted).
- **Declared unchanged items (report-only):** Fold hinges (`src/garment/template.rs:2024-2044`) and `audit::report` scaling remain untouched on this branch; see the `fix2` delivery report for fold-hinge proposal and `200`/`400`/`800`-seam audit timings.

## v0.2.9 Track A fix: symmetric `weld_pairs`, seam-setting preservation, and review lows (`t3/v029-trackA-fix`) — 16 December 2026

Closed findings `B1`, `M1`, `L1`, and `L2` from `review-v029-trackA-carbon.md` plus all hostile items `H01`–`H16` from `hostile-v029-afix.md` on `t3/v029-trackA-fix` branched from `cba3e23`, without changing serialized format versions (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` `format_version: 1` / `min_reader_version: 1`) or weakening/modifying any pre-existing test:

- **B1 — Symmetric `weld_pairs` and `<= 10 µm` interior cycle-stop slivers (`src/garment/seam/exclusions.rs`, `tests/weld.rs`):**
  - Updated `compute_weld_pairs_for_seams` to project `closed_multilayer_subs` from **both** `link.e_a` and `link.e_b` onto `link.s_span` (merging side-B spans only where not already covered by side-A within `EPS = 1e-12`), making `weld_pairs` invariant under swapping any seam's A/B sides within `EPS` while keeping 0-ULP bit-identity on all working stacks.
  - Added `expand_closed_multilayer_slivers` after populating `closed_multilayer_subs` in `compute_exclusions_and_welding`: propagates `>= 3`-layer status across closed `EdgeLink`s via order-independent midpoint inclusion BFS so `<= 10 µm` cycle-stop slivers inside a `>= 3`-layer stretch are excluded from welding without expanding into genuine 2-layer overhangs, acyclic stacks, or unshifted cycles.
  - Added `CO_REFINE_SNAP_LIMIT_M = CO_REFINE_SNAP_M + 1e-12` (`10 µm + 1 pm` window) in `snap_alpha_for`, `co_refine_1d`, and `component_has_shifted_self_cycle` (shared by `compile()` and `audit::report()`), accepting exact `10.0 µm` decimal shifts (and shifts up to `10 µm + 1 pm`, including composite multi-cycle accumulated displacements landing within `1 pm` above `10 µm`) while keeping `10.1 µm` and `11 µm` rejected and leaving `non_sliver_qualifying_subs` / `component_is_non_sliver` / `eps_alpha` at `CO_REFINE_SNAP_M = 10 µm`.
  - Added `H01`–`H08` and `H16` in `tests/weld.rs` (`24 passed, 0 failed`), verifying shift thresholds `[1, 4, 9, 10, 11, 100]` µm (plus `10.1 µm` translation), 16 side masks × 24 panel orders, 16 side masks × 24 seam orders, and all 24 × 24 panel×seam orders at masks `0` and `15`, partial ranges, `>= 3`-layer stacks (3, 4, 5 layers), `<= 10 µm` vs `> 10 µm` neighbor 2-layer stretches, torn/zipper/`inactive_seams` stacks, and curved/eased H16 bit-identity targets (side-swap symmetry checked within UV tolerance).
- **M1 — Seam-map preservation across all authoring cut/rename/copy/archive/restore commands (`src/authoring/topology.rs`, `src/authoring/clipboard.rs`, `src/garment/template.rs`, `src/authoring.rs`, `tests/authoring.rs`):**
  - `split_crossing_seams` now returns `Result<Rewritten, String>` and `split_along` calls `sewn_edit::carry_seam_data`, fixing `Command::CutAndSew` and `Command::SlashSpread` (copies `inactive_seams`, `seam_folds`, `seam_strengths` to both halves; refuses any crossing seam carrying an entry in `seam_zippers` or `seam_tears` with an explicit error—matching `DartCutSew`, including `closed == 0`/`1` or one-half tears—while leaving all five maps on untouched seams intact).
  - `PatternClipboard::capture` now filters `seam_tears`, `seam_strengths`, and `inactive_seams` strictly to captured seam IDs (eliminating bystander ID leaks), and `PatternClipboard::carry_settings` (via `restore`) now carries all five maps across all callers: `Command::Paste`, `ArchivePanels`/`RestoreArchived`, `"Add garment"` (`atelier/garment_files.rs`), agent add-garment (`agent_build.rs`), and UI Copy (`atelier/selection.rs`). Restoring archived assemblies saved by `v0.2.8` (`6742fd2`) now honors the internal `inactive_seams`, `seam_tears`, and `seam_strengths` that `v0.2.8` already captured inside `ArchivedPieces.pieces`.
  - Added five optional `#[serde(default, skip_serializing_if = "...::is_empty")]` seam-setting maps to `ArchivedPieces` (`seam_folds`, `seam_zippers`, `seam_tears`, `seam_strengths`, `inactive_seams`) so `ArchivePanels` -> `RestoreArchived` preserves all five maps across crossing and internal seams, seam-ID collisions, deleted board partners (no orphan keys), JSON / `.fcraft` save/reload while archived, and undo/redo, while keeping serialized JSON byte-identical when empty. Note: unreleased pre-fix dev builds refuse documents containing non-empty archived crossing-seam maps with an `"unknown field"` error (under the pre-release `.fcraft` convention documented in `docs/fcraft.md`), while pre-fix documents keep opening cleanly.
  - Added `H09`–`H13` (`track_a_fix_m1` module) in `tests/authoring.rs` (`17 passed, 0 failed`) auditing every cut, rename, copy, archive, and restore command with undo/redo JSON exactness.
- **L1 & L2 (`docs/sewing-audit.md`, `tests/sewing_audit.rs`, `src/atelier/seams_ui.rs`):**
  - Qualified `docs/sewing-audit.md` `valid` vs `template.compile().is_ok()` with the two inherited `71da698` exceptions (suppressed seams with unequal lengths/`invalid_correspondence`, and unknown IDs or out-of-range values in seam simulation maps) without altering `71da698` audit behavior; added `H15` in `tests/sewing_audit.rs` (`17 passed, 0 failed`).
  - Added `seams_ui::seam_row_reference` so clicking a seam row in the piece inspector selects the reference matching the chosen piece (including chain tails `a_tail`/`b_tail`), falling back to `seam.a` only when no piece is chosen or matched; added `H14` in `src/atelier/seams_ui.rs`.
- **Cross-revision bit-identity (`cba3e23` vs `t3/v029-trackA-fix`):** verified 0-bit identical SHA-256 digests across all 6 components (`mesh`, `seams`, `weld_pairs`, `junction_vertices`, `contact_exclusions`, `weld_output`) on `33 / 33` targets (23 old/2-layer garments + 10 working multi-layer stacks).
- **Not verified in this run:** GPU VBD stepping, GPU contact search, GPU gradient checks, interactive window rendering/mouse-event smokes, and native macOS / Windows builds or tests (CPU-only Linux x86-64 verification).
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, log in `~/Developer/wt/logs-v029-afix/afix-full-cpu.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3690 / 3690`, exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Desktop CPU unit tests: `--bin cloth-fit` (`464 passed, 0 failed, 2 ignored`), `--lib` (`309 passed, 0 failed, 0 ignored`).
  - Targeted suites (all `0 failed`): `tests/weld.rs` (`24 passed`), `tests/multilayer_seams.rs` (`55 passed`), `tests/authoring.rs` (`17 passed`), `tests/pattern_archive.rs` (`3 passed`), `tests/sewing_audit.rs` (`17 passed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-afix-cpu.service`): `218` suites, `1,482` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698` and `cba3e23`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 final polish (A6): `review-v029-a5.md` lows L1–L2 (`t3/v029-multilayer-seams`) — 16 December 2026

Closed the two low findings from `review-v029-a5.md` in a single commit on top of `9d99c44` (`t3/v029-multilayer-seams`), without changing serialized formats, touching Front 2 files, or modifying any test that existed on `v029-base` (`71da698`):

- **L1 (`src/agent_ops.rs::seam_side`, pre-existing `71da698` shared-code fix):** relaxed the minimum normalized span check from `to - from < 0.01` to `to - from < 0.01 - 1e-12` so exact `1%` decimal stretches whose binary64 subtraction falls 1–2 ULPs below `0.01` (such as `0.21 - 0.20 = 0.009999999999999981` on a `0.40 m` edge with `from_cm: 8.0, to_cm: 8.4` or a `0.10 m` edge with `from_cm: 2.0, to_cm: 2.1`) pass uniformly while spans strictly below `1%` by more than `1e-12` remain rejected. Added `agent_ops::tests::seam_side_minimum_span_slack_accepts_exact_one_percent_and_rejects_smaller` covering the `0.40 m` (`8.0..8.4 cm`) and `0.10 m` (`2.0..2.1 cm`, `5.6..5.7 cm`) reproducers (verified failing before the fix) plus a full `100..=1000 mm` (`1 mm` step) × `100` exact-`1%` interval sweep (accepting both rational decimal and product forms, and rejecting `0.01 - 2e-12`, `0.01 - 1.01e-12`, `0.99%`, `0.5%`, zero-width, and reversed spans).
- **L2 (`docs/agents.md`):** documented `stack: true` (`false` by default) in the `sew` row of the agent tool table for adding another layer to an already-sewn stretch.
- **Not verified in this run:** GPU VBD stepping, GPU contact search, GPU gradient checks, interactive window rendering/mouse-event smokes, and native macOS / Windows builds or tests (CPU-only Linux x86-64 verification).
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, log in `~/Developer/wt/logs-v029-f3/a6-full-cpu.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3690 / 3690`, exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `src/lib.rs` (`262 passed`, including `26` `agent_ops::`), `tests/agent.rs` (`10 passed`), `tests/p1_sdf_arrange_and_comfort.rs` (`5 passed`), `tests/fcraft.rs` (`32 passed`), `tests/multilayer_seams.rs` (`55 passed`), `tests/weld.rs` (`15 passed`), `tests/spec_json_import.rs` (`17 passed`), `tests/sewing_audit.rs` (`16 passed`), `tests/authoring.rs` (`12 passed`), `tests/wear_over.rs` (`5 passed`), `Doc-tests fashioncraft` (`1 passed`), and desktop CPU unit tests `--bin cloth-fit -- board:: sewing_ui:: selection:: seams_ui:: i18n::` (`105 passed, 0 failed, 0 ignored`, `360` filtered out).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a6-verify.service`, runtime `38m 46s`): `218` suites, `1467` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698` in `base-check-trench.log`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 Step 5 (A5): Step 4 review lows (L1–L3), `.fcraft` 3-layer round-trip, and final documentation pass (`t3/v029-multilayer-seams`) — 16 December 2026

Completed the final Step 5 round of v0.2.9 front 3 (multi-layer seams, Spec §7 and §9.4 Step 5) on `t3/v029-multilayer-seams` on top of `27dab1a`, without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` `format_version: 1` / `min_reader_version: 1`), touching Front 2 files, or modifying any test that existed on `v029-base` (`71da698`):

- **Commit 1 (`d11ed03`) — Step 4 review low findings L1–L3 (`src/agent_ops.rs`, `src/atelier/sewing_ui.rs`):**
  - **L3 (`src/agent_ops.rs::seam_side`, pre-existing `71da698` shared-code fix):** replaced the double division `c / 100. / length` with a single division `(c * 10.0) / (length * 1000.0)` and `1e-12` endpoint clamping to exact `0.0` / `1.0`, fixing 1-ULP false `to > 1.0` rejections when passing `to_cm` equal to `describe_pieces`'s millimetre-rounded edge length (e.g. `0.144 m` edge with `from_cm: 7.2, to_cm: 14.4`). Added `seam_side_single_division_accepts_exact_mm_endpoints_without_ulp_drift` covering the `0.144 m` reproducer, all `901` exact-mm lengths in `10..=100 cm` (`from_cm = 0` and half-to-end with `to_cm = length`), `1e-12` endpoint clamping, and out-of-range rejection.
  - **L1 (`src/atelier/sewing_ui.rs::{begin_add_seam_layer, start_add_seam_layer}`):** routed `Atelier::begin_add_seam_layer` through `self.set_authoring_tool(Tool::Sew, false)` like `begin_seam_edit`, and cleared 3D modal tools (`eyedropper`, `measure3d`, etc.) plus `selection.seam_card` and `selection.board_menu` inside `start_add_seam_layer`. Added `add_seam_layer_clears_3d_modal_tools_and_cards_like_tool_switch`.
  - **L2 (`src/atelier/sewing_ui.rs`):** added `edit_tool_edge_click_preserves_ends_t_and_status_while_sew_tool_updates_them` verifying that `pick_sewing_boundary_in` in `Tool::Edit` preserves `ends_t`, `reverse`, `ends`, and `status` untouched while the same clicks in `Tool::Sew` still update them.
- **Commit 2 (Step 5) — `.fcraft` 3-layer round-trip & final documentation pass (`tests/fcraft.rs`, `docs/architecture.md`, `docs/ogc.md`, `docs/documents-and-sewing.md`, `docs/sewing-audit.md`, `docs/handoff.md`):**
  - Added two platform-robust CPU tests in `tests/fcraft.rs` (zero recorded hashes or machine-specific bit patterns; all existing `71da698` tests untouched):
    - `multilayer_three_layer_fcraft_round_trips_and_invalidates_stale_cache`: saves a synthetic 3-layer garment (with non-empty `extra_seam_exclusions`, sub-interval `weld_pairs`, and a 2-step CPU VBD drape cache) to `.fcraft`, checks `manifest.json` (`format_version: 1`, `min_reader_version: 1`), `project.json` round-trip, `cache/state.json` `mesh_signature` match, unwelded `cache/triangles.u32`, bit-identical retained drape state on reload/recompile, deterministic re-save bytes, loose JSON round-trip, and stale-cache invalidation with the exact warning `"The saved drape was dropped (it was made for a different pattern or mesh); simulate again."` when removing or adding the 3rd layer.
    - `two_layer_projects_keep_identical_fcraft_bytes_and_format_v1`: verifies `two_panel_demo` and all six `examples/templates/*.json` 2-layer fixtures stay `format_version: 1` / `min_reader_version: 1` with empty `extra_seam_exclusions`, `weld_pairs == None`, and byte-identical re-saves, and verifies adding then removing or undoing a 3rd layer restores byte-identical 2-layer `.fcraft` bytes.
  - Independently verified cross-commit `.fcraft` byte-identity against `v029-base` (`71da698`) via headless `fashioncraft-cli mcp --headless` `save_project` across `8 / 8` existing 2-layer projects (`tests/fixtures/legacy-projects/{fashioncraft-0.2.8,clothcraft-upstream}` with cached drapes + all six `examples/templates/{two-panel,local-ease,tshirt,dress,curved-panels,partial-chain}.json`).
  - Synchronized `docs/architecture.md`, `docs/ogc.md`, `docs/documents-and-sewing.md`, `docs/sewing-audit.md`, and `docs/handoff.md` to reflect the complete shipped v0.2.9 multi-layer seams implementation and its declared limits.
- **Known limits & what was not verified:**
  - **Not verified in this run:** GPU VBD stepping, GPU contact search, GPU gradient checks, interactive window rendering/mouse-event smokes, and native macOS / Windows builds or tests (CPU-only Linux x86-64 verification).
  - **Known v0.2.9 limits:**
    - Per-point cap `MAX_LAYERS_PER_POINT = 8` transitive layers and `MAX_CUTS_PER_EDGE = 4096` co-refinement cuts per edge.
    - Composite multi-cycle shared-edge shifts where each individual cycle is within `10 µm` may be accepted (deterministic and order-independent; ease can amplify combined shifts).
    - Single-piece deactivated-panel audit warnings do not simulate simultaneous multi-piece reactivation (authoring still enforces Rules 1–4 transactionally on multi-piece reactivation).
    - A closed ring whose ends overlap when both ends sew to the same partner edge is rejected by Rule 2.
    - `CompiledGarment::junction_vertices` stays empty until Front 2 (`t3/v029-crossing-lines`) populates it from its arrangement.
    - Non-manifold $N$-way export welding is deferred (v0.2.10+); `weld::weld` retains its two pre-existing `71da698` exceptions (sewn internal lines and short unsewn mesh edges at multi-piece plain-seam corners), while multi-layer seams add none.
    - Non-coplanar piercing intersections at import time remain outside `separate_coplanar_stacks` and are still diagnosed by `OgcWorld::validate_start` / `sdf_arrange`.
    - Extended 2D board multi-layer visuals (parallel stripes, tangent chip staggering, click-cycling, multi-row context delete menu, `seam_walk` layer cycling, Piece inspector stack grouping) remain deferred to v0.2.10+.
    - Known Linux x86-64 baseline failure `garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium` matches `v029-base` (`71da698`) identically.
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, log in `~/Developer/wt/logs-v029-f3/a5-full-cpu.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3690 / 3690`, exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `src/lib.rs` (`261 passed`, including `25` `agent_ops::`), `tests/fcraft.rs` (`32 passed`), `tests/multilayer_seams.rs` (`55 passed`), `tests/weld.rs` (`15 passed`), `tests/spec_json_import.rs` (`17 passed`), `tests/sewing_audit.rs` (`16 passed`), `tests/authoring.rs` (`12 passed`), `tests/wear_over.rs` (`5 passed`), and desktop CPU unit tests `--bin cloth-fit -- board:: sewing_ui:: selection:: seams_ui:: i18n::` (`105 passed, 0 failed, 0 ignored`, `360` filtered out).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a5-verify.service`): `218` suites, `1466` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698` in `base-check-trench.log`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 Step 4 (A4): review L1 manifold wording, agent multi-layer tools, and minimal safe desktop UI (`t3/v029-multilayer-seams`) — 16 December 2026

Implemented review low finding `L1` from `review-v029-a3.md` as a standalone first commit (`28024dc`), followed by Step 4 (Spec §6.1, §6.2, and §9.4 Step 4) on top of `28024dc` (`t3/v029-multilayer-seams`) without changing serialized formats, touching Front 2 files, or modifying any test that existed on `v029-base` (`71da698`):

- **Commit 1 (`28024dc`) — Qualify 2-manifold export wording (`docs/architecture.md`, `docs/sewing-audit.md`, `docs/handoff.md`, `src/garment/seam.rs`, `tests/weld.rs`):**
  - Replaced unqualified `"strictly 2-manifold"` wording with explicit statements of the two pre-existing `71da698` `weld::weld` exceptions (an internal line sewn to another piece's edge/internal line produces a 3–4 face two-sided seam edge, and multi-piece corners with very short unsewn mesh edges between plain seams can produce 3–4 face edges), clarifying that multi-layer seams add none.
- **Commit 2 (Step 4) — Agent tools (`src/agent_ops.rs`, `src/agent.rs`, `src/agent_guide.rs`):**
  - Added optional `"stack": {"type": "boolean"}` (default `false`) to the `sew` tool schema (`src/agent.rs`) and `agent_ops::sew`; fixed `seam_side` to check interval overlap (`OVERLAP_EPS = 1e-12`, `same_boundary` handling both v2 named edges and v1 `Side` rectangles across all `s.references()` including `a_tail`/`b_tail`) after computing `[from, to]`, so disjoint and abutting `from_cm/to_cm` stretches succeed with default `stack: false` while overlapping stretches return an `"already sewn"` error naming the actual overlapping seam and guiding `stack: true`, `remove_seam`, or `from_cm/to_cm`.
  - Appended a confirmation note to `Plan.done` whenever `sew` with `stack: true` overlaps existing seam(s), naming each shared boundary and its overlapping existing seam ID(s) (omitted on unsewn edges).
  - Updated `seam_edit` description (`src/agent.rs`) to clarify `remove` deletes only the named seam layer, and added a one-line `stack: true` note to the `"sewing"` topic in `src/agent_guide.rs`.
  - Extended `describe_pieces` with `"seams"` arrays on outer segments (preserving `"seam"` for backwards compatibility) and on `internal_lines`; extended `piece_detail` `internal_lines` with `"seams"`; extended `describe_seams` with deduplicated `"shared_with"` over positive interval overlaps (`> 1e-12`), omitted when empty so 2-layer `describe_seams` and `scene_summary` stay byte-identical.
- **Commit 2 (Step 4) — Minimal safe desktop UI & EN/ES/ZH i18n (`src/atelier/{board.rs, edges_3d.rs, seam_links.rs, sewing_ui.rs, seams_ui.rs, i18n.rs, chinese.rs}`, `scripts/zh_cn/zh/v029_multilayer_seams.tsv`):**
  - Added `seams_at_boundary` and `unique_seam_at_boundary` (`Some` iff `matches.len() == 1`, `None` on `0` or `> 1`) in `src/atelier/board.rs`; replaced `seam_at_boundary` in `apply_board_context_menu_hit` (both internal-line and outer-edge paths, preserving an explicit `selection.seam` only when `matches.contains(id)` at cursor `t`) and `focus_edit_drag_for_part`.
  - Updated `pick_sewing_boundary(..., shift_held: bool)` (`src/atelier/sewing_ui.rs`, delegating to pure window-free `pick_sewing_boundary_in`) and plumbed `shift_held` from all three call sites (`board.rs` corner-snap and normal hit paths, and `edges_3d.rs`): stacked edges set `selection.seam = None` and intercept in `Tool::Sew` when `!matches.is_empty() && !shift_held`, so `Delete` returns `DeleteResolution::Blocked("Select one seam in the seam list to delete it")` rather than silently deleting `seams[0]`, while `Shift+click` in `Tool::Sew` starts a new layer directly (and `Shift` in `Tool::Edit` never switches tools or starts a draft).
  - Added the compact `"+ Add layer"` button to `sewing_card` (`sewing_ui.rs`, delegating to `start_add_seam_layer`), switching `tool = Tool::Sew` and clearing stale draft state (`ends`, `ends_t`, `sewing`, `selection.seam`, `reverse`, `ease`, `error`) before selecting the boundary so it works cleanly from both `Tool::Edit` and `Tool::Sew`.
  - Fixed `seams_ui::{existing_seams, seam_table}` piece seam filtering via shared `seam_matches_piece` using `s.references().any(|r| r.panel == p)` so chain tails and stacked seams appear with exact header-count parity.
  - Added EN/ES/ZH translations for `"+ Add layer"` (`"+ Añadir capa"` / `"+ 添加缝合层"`), passing `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3690 / 3690`).
- **Tests added (all 22 hostile constructions from `hostile-v029-a4.md`, zero `71da698` tests modified):**
  - `src/agent_ops.rs`: `hostile_a4_01`–`hostile_a4_09` (`9` new unit tests covering `stack: false` / `stack: true` attribution, disjoint/abutting ranges, Rules 1–4 transactional rejection, `seam_edit` single-layer isolation & undo/redo, schemas/guide, `describe_pieces`/`piece_detail` outer & internal lines, `describe_seams` `shared_with` & live state, 2-layer `scene_summary` byte-identity, and star vs cycle warnings).
  - `src/atelier/{board.rs, sewing_ui.rs, seams_ui.rs, i18n.rs}`: `hostile_a4_10`–`hostile_a4_22` (`13` new desktop CPU unit tests covering `seams_at_boundary`/`unique_seam_at_boundary`, 2D/3D left-click, right-click context menu, drag, explicit layer delete & re-blocking, disjoint/hybrid partial edges, `"+ Add layer"` stale-draft cleanup, `Shift+click` in `Tool::Sew` vs `Tool::Edit`, Piece seam inspector tails & count parity, EN/ES/ZH translations, and 3-path Agent vs `"+ Add layer"` vs `Shift+click` template/physics equivalence).
- **Updated docs & declared limits:** `docs/documents-and-sewing.md`, `docs/handoff.md`. Extended multi-layer 2D board visuals (parallel stripes, tangent chip staggering, click-cycling, multi-row context delete menu) remain deferred (v0.2.10+). Interactive window rendering/mouse-event smoke was not run (CPU-only verification).
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/a4-full-cpu.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `python3 scripts/zh_cn/fc_i18n_tools.py check . scripts/zh_cn/zh --strict-complete` (`3690 / 3690`, exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `src/lib.rs` (`260 passed`, including `25` `agent_ops::` + `agent_guide::`), `tests/wear_over.rs` (`5 passed`), `tests/multilayer_seams.rs` (`55 passed`), `tests/authoring.rs` (`12 passed`), `tests/sewing_audit.rs` (`16 passed`), `tests/weld.rs` (`15 passed`), `tests/spec_json_import.rs` (`17 passed`), desktop CPU unit tests `--bin cloth-fit -- board:: sewing_ui:: selection::` (`84 passed, 0 failed`), and `--bin cloth-fit -- board:: sewing_ui:: selection:: seams_ui:: i18n::` (`103 passed, 0 failed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a4-verify.service`, runtime `38m 30s`): `218` suites, `1463` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698` in `base-check-trench.log`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.
  - Pending: Step 5 (`.fcraft` 3-layer round-trip check & final doc pass). `CompiledGarment::junction_vertices` stays empty until Front 2 lands.

## v0.2.9 front 3 Step 3 (A3): review L1/L3 per-link overlap slack, sub-interval export welding, and coplanar parametric importer separation (`t3/v029-multilayer-seams`) — 16 December 2026

Implemented review low findings `L1` and `L3` from `review-v029-a2c.md` as a standalone first commit (`e7b26f9`), followed by Step 3 (Spec §4.5 and §8) on top of `e7b26f9` (`t3/v029-multilayer-seams`) without changing serialized formats, touching Front 2 files, or modifying any test that existed on `v029-base` (`71da698`):

- **Commit 1 (`e7b26f9`) — Per-link capped overlap slack & `hostile_13` numbering (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs`, `tests/multilayer_seams.rs`):**
  - Replaced edge-global `ExtractedEdgeLinks::overlap_eps_alpha` with per-link `EdgeLink::{overlap_eps_a, overlap_eps_b}` computed from each link's own `delta_k` via `overlap_eps_alpha_for(delta_k) = ((EPS + OVERLAP_ULP_SLACK) / delta_k + OVERLAP_ULP_SLACK).min(MAX_OVERLAP_EPS_ALPHA)` where `MAX_OVERLAP_EPS_ALPHA = 1.0 - 1e-6 < 1.0` (strictly below the normalized edge length so synthetic micro-edges with `delta_k <= 1e-12` never saturate to `>= 1.0` and hide full-edge overlaps).
  - Updated `find_overlapping_edges`, Rule 1 Part B (`by_seam_edge`), and Rule 2 Level 2 (`sweep_distinct_seam_overlaps_per_span`) to maintain Pareto frontiers over `(eps, hi)` so an unrelated longer collinear line on the same canonical mesh edge can never widen or shadow a tighter-tolerance overlap between shorter links (when all links on an edge share one `delta_k`, the frontier has size 1).
  - Added both crate-internal L1 reproducers in `src/garment/seam/ownership.rs` (`per_link_overlap_slack_decouples_unequal_collinear_lines`, `synthetic_sub_1e12_delta_k_caps_overlap_eps_below_edge_length`), the 3,503-case overlap-slack sweep matching `71da698` (`l1_full_3503_case_overlap_slack_sweep_matches_71da698`), and fixed the `hostile_13` comment numbering gap (`L3`).
- **Commit 2 (Step 3) — Sub-interval export welding (`src/weld.rs`, `src/garment/seam/exclusions.rs`, `tests/weld.rs`, `tests/multilayer_seams.rs`):**
  - Switched `src/weld.rs:184` from `for [a, b] in &seam.pairs` to `for [a, b] in seam.weld_pairs()` (zero other changes in `src/weld.rs`), leaving `CompiledSeam.pairs` untouched for all other callers (`sdf_arrange.rs`, `agent_check.rs`, export tests) and exporting every 2-layer garment bit-identically (`weld_pairs == None`).
  - Fixed a pinched non-manifold bow-tie vertex defect caught by hostile Construction 2 (`2a_full`): when a 3rd-layer seam overlapping a multi-layer stretch in `uf_all` is torn (`!seam.torn.is_empty()`), `compute_weld_pairs_for_seams` now still runs its closed-2-layer interval filter on that torn seam (`torn_multilayer_seams`) so isolated torn endpoints (`s = 0.0`, `s = 1.0` in raw `pairs`) are dropped (`weld_pairs = Some(vec![])` when 100% torn) instead of pinching the torn layer's corners onto the welded 2-layer seam. Updated branch-only Step 2 assertion `tests/multilayer_seams.rs::hostile_09` (`c.seams[1].weld_pairs`: `None` → `Some(vec![])`) accordingly; `c.seams[0].weld_pairs` remains `None` and 2-layer garments hit the fast path unchanged.
  - Added 12 hostile welding tests in `tests/weld.rs` (Constructions 1–11 and 24b: belt loop on nonmatching 2-layer seam + thick OBJ/GLB/FBX, full vs half torn 3rd layer bit-identical to inactive baseline, staggered 3-layer eased + mixed `reverse_b`, full 3-layer matching/nonmatching/cycle and 8-layer chain, M:N chain joint one-sided limits with zero bow-tie vertices, reversed leaf + `flipped_panels`, interior & abutting partial ranges, functional zippers with reversed `b_tail` + notches, `PolygonPattern.holes` welt pocket + `MirrorLink`, same-run bit-identical 2-layer export suite, rigged 104-bone Anny GLB/FBX invariance + 3-layer rigged sanity, and 24-permutation determinism).
- **Commit 2 (Step 3) — Coplanar parametric importer separation (`src/garment/spec_json_import.rs`, `tests/spec_json_import.rs`):**
  - Added `ImportOptions.separate_coplanar_stacks_m: f64` defaulting to `0.004` m (`4 mm`, strictly above `3 mm` default OGC radius; `0.0` disables; negative/non-finite rejected by `validate_options`).
  - Added `separate_coplanar_stacks` running after `build_seams` (preserving raw `reverse_b` inference) and before `template.compile()`: pre-filters strictly to panels referenced by seams sharing a multi-layer boundary interval (`lo1.max(lo2) < hi1.min(hi2) - 1e-12`), builds the undirected coplanar overlap graph $G_{\text{ov}}$ (`|n_p · n_q| >= 1 - 1e-4`, symmetric plane separation `< step_m`, exact ear-clipped 2D triangle-triangle intersection area `> 1e-6 m²` invariant to projected CW/CCW winding and non-convex cutouts), orders each connected component by `(sewn_degree desc, panel_index asc)`, chooses outward `n_ref` with `n_first` fallback when `|signed_dist| <= 1e-9`, and assigns offsets via greedy graph coloring persisted as `+= n_ref * (color * step_m)` in `Panel.placement.translation`. `Mesh.uv` and all non-multi-layer imports stay bit-identical (`0.0 m` delta).
  - Added 13 hostile importer tests in `tests/spec_json_import.rs` (Constructions 12–24a covering all Spec §8 Required Importer Tests: zero-delta invariance on non-multi-layer and unrelated overlapping panels, `step_m` scaling/`0.0` disable, pre-separated `12 mm`/`4.05 mm` untouched vs `1.5 mm` incremental `+=`, 1-row `10 mm` and `30 mm` coplanar $K_3$ strips with R2-H2 `separate_for_ogc` blind-spot proof, direct `VbdSolver::new`, seam closure `< 2 mm`, and `serde_json` round-trip, 5 disjoint pleats + mixed 3-color lining greedy coloring, `x = 0` side-seam `n_first = ±X` fallback, cluster-at-bbox-centroid oblique normal, oblique off-center outward/inward flip, 2D-mirrored `build_seams` ordering + `180°` anti-parallel normal, non-convex keyhole bay vs solid bar, exact `0.00`/`0.90`/`1.10 mm²` area threshold, `0.70°`/`179.30°` vs `0.95°`/`179.05°` parallel tolerance, and 16-permutation JSON determinism).
- **Updated docs & declared limits:** `docs/architecture.md`, `docs/sewing-audit.md`, `docs/handoff.md`. Non-manifold $N$-way export welding remains deferred (v0.2.10+); welded export adds no non-manifold edges on multi-layer seams while retaining two pre-existing `weld::weld` exceptions already present on `71da698` (an internal line sewn to another piece's edge or internal line gives a two-sided edge with 3–4 incident faces, and multi-piece corners with very short unsewn mesh edges between plain seams can give edges with 3–4 incident faces); non-coplanar piercing intersections remain outside import-time coplanar separation; `obj_export::quads` retains its pre-existing `HashMap` tie-breaking on equal-score quads.
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/a3-full-cpu.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), `cargo build --locked -j 10` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `src/lib.rs` (`251 passed`, including `23` `garment::seam::`), `tests/weld.rs` (`15 passed`), `tests/spec_json_import.rs` (`17 passed`), `tests/rigged_export.rs` (`7 passed`), `tests/multilayer_seams.rs` (`55 passed`), `tests/authoring.rs` (`12 passed`), `tests/sewing_audit.rs` (`16 passed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a3-verify.service`, runtime `38m 51s`): `218` suites, `1454` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698` in `base-check-trench.log`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.
  - Pending: Step 4 (agent `stack: true` + desktop UI `Delete` guard / `"+ Add layer"`) and Step 5 (`.fcraft` 3-layer round-trip). `CompiledGarment::junction_vertices` stays empty until Front 2 lands.

## v0.2.9 front 3 Step 2 correction (A2c): 1e-12 abutting fast-path preservation, non-sliver Part (b)/weld guard, and review fixes (`t3/v029-multilayer-seams`) — 16 December 2026

Applied the Step 2 review correction commit on top of `cccb6c1` (`t3/v029-multilayer-seams`) resolving blocking finding `B1` and low findings `L1`–`L4` without altering Rules 1–2, serialized formats, `src/weld.rs`, or any test that existed on `v029-base` (`71da698`):

- **Exact `1e-12` boundary-parameter touching preservation (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs` — fixes `B1`):**
  - Added `OVERLAP_ULP_SLACK = 8.0 * f64::EPSILON`, `overlap_eps_alpha_for(min_delta_k, eps_alpha) = eps_alpha.max((EPS + OVERLAP_ULP_SLACK) / min_delta_k + OVERLAP_ULP_SLACK)`, and `ExtractedEdgeLinks::overlap_eps_alpha` (leaving `eps_alpha` unchanged for cut deduplication, 1D co-refinement, `build_1d_components`, and `PointKey` lookup).
  - Wired `overlap_eps_alpha` into `find_overlapping_edges`, Rule 1 Part B (`by_seam_edge`), and Rule 2 Level 2 (`edge_pair_map`), and matched `71da698`'s pairwise overlap predicate `lo < furthest.min(hi) - eps` across `find_overlapping_edges`, Rule 1 Part A/B, and `sweep_distinct_seam_overlaps`. Whole-boundary `1e-12` touching intervals are never falsely flagged as overlapping regardless of `MAX_EPS_ALPHA` on micro-edges (`min_delta_k < 1e-8`) or 1–4 ULP rounding in edge-local `alpha` (`v0 > v1` / `v0 < v1`, any `nx`, all four sides).
- **Non-sliver guard on Part (b) exclusions and `closed_multilayer_subs` (`src/garment/seam/exclusions.rs` — fixes `B1`):**
  - Added `non_sliver_qualifying_subs` merging contiguous qualifying sub-intervals per canonical edge and checking `full_edge || (c1 - c0) * edge_len_m > CO_REFINE_SNAP_M` (10 µm), guarding both Part (b) `qualifies_1d` (`scope_ii_points` + `raw_1d_pairs`) and `closed_multilayer_subs` while keeping `component_is_non_sliver` on `redundant_cycles` and returning on the fast path whenever no non-sliver component or arrangement junction qualifies. Isolated `<= 10 µm` slivers never emit `extra_seam_exclusions` or flip `weld_pairs` from `None` to `Some`, while interior `<= 10 µm` slices inside macroscopic multi-layer stretches (such as staggered 8-layer switches) keep their multi-layer classification.
- **Review low findings `L1`–`L4`:**
  - `L1` (`docs/documents-and-sewing.md`, `docs/sewing-audit.md`): replaced stale `"deactivated-panel cohort"` phrasing with per-conflicting-suppressed-seam and per-deactivated-panel wording, and documented the compiled edge-overlap tolerance preservation.
  - `L2` (`tests/multilayer_seams.rs`): tightened `hostile_01`, `hostile_06`, and `hostile_07` compiled-warning assertions to verify every remaining warning is an expected `"unequal total or notch-interval lengths"` ease warning.
  - `L3` (`tests/multilayer_seams.rs`): tightened `hostile_12` closure limit to `1.0 mm` and added a dynamic negative control (`install_legacy_world`) on both `12a_mixed` and `12b_same_host` proving both fail without Part (b) exclusions.
  - `L4` (`src/garment/seam/exclusions.rs`): replaced linear `.iter().any(...)` scans for `seam.torn`, `closed_multilayer_spans`, and `joints` in `compute_weld_pairs_for_seams` with sorted-span `partition_point` binary searches.
- **New & extended tests (zero `71da698` tests modified):**
  - `tests/multilayer_seams.rs`: added standalone `b1_case_a`, `b1_case_b`, `b1_case_c1`, `b1_case_c2` (all four verified failing on `cccb6c1` before the fix; passing after with exact legacy exclusions, `weld_pairs == None`, 10-step bit-identical VBD, and coexisting 3-layer stack Rule 1 Part B / Rule 2 Level 2 checks), strengthened `hostile_13` (1.0e-12 refined edge, compiled `delta_k < 1e-8` micro-edge next to macro-edges, 4-side × `nx ∈ {1,2,3,7}` × `0.5e-12..1.0e-12` sweep across different partners/same partner/self-fold, and 2 µm sliver fast-path test), and extended `existing_garment_contact_exclusions_unchanged` with all four abutting `1.0e-12` cases.
  - `src/garment/seam/exclusions.rs` & `src/garment/seam/ownership.rs`: added unit tests for `delta_k = 5e-9 < 1e-8` micro-edges adjacent to `0.5` macro-edges in both ascending and descending vertex orders (positive `1.0e-12` touch + negative `1.0e-10` overlap control across `find_overlapping_edges`, Rule 1 Part B, Rule 2 Level 2, and `compute_exclusions_and_welding`), plus 2 µm isolated-sliver fast-path test.
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/a2c-*.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `garment::seam::*` (`21 passed`), `tests/multilayer_seams.rs` (`54 passed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a2c-verify.service`): `218` suites, `1426` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698` in `base-check-trench.log`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 Step 2 (A2): Part (b) 1D exclusions, unified 0D+1D PointKey UF, sub-interval `weld_pairs`, and physics suite (`t3/v029-multilayer-seams`) — 16 December 2026

Implemented Step 2 on top of the A1d first commit (`5983c4f`) on `t3/v029-multilayer-seams` without touching `src/weld.rs` (Step 3), Front 2 files, serialized formats, or any test that existed on `v029-base` (`71da698`):

- **Unified Part (b) 1D exclusions, 0D+1D `PointKey` UF, `weld_pairs`, and active closed-cycle warnings (`src/garment/seam/exclusions.rs`, `src/garment/seam.rs`, `src/garment/seam/ownership.rs`, `src/garment/template.rs`):**
  - Added `pub weld_pairs: Option<Vec<StitchGuide>>` and `pub fn weld_pairs(&self) -> &[StitchGuide]` on `CompiledSeam` (returning `self.weld_pairs.as_deref().unwrap_or(&self.pairs)`, initialized `None` in `CompiledSeam::compile_until_ref` and on tack `CompiledSeam` literals in `template.rs`). Existing 2-layer seams keep `weld_pairs == None` and zero regression; `src/weld.rs` remains untouched until Step 3.
  - Added `compute_exclusions_and_welding` in `src/garment/seam/exclusions.rs` running in a single canonicalized pass over active seams:
    - Fast path when `junction_vertices.is_empty() && overlapping_edges.is_empty()` returns empty `extra_seam_exclusions`, `vec![None; seams.len()]`, and empty `redundant_cycles` (guaranteeing exact legacy exclusions and bit-identical trajectories on all existing 2-layer garments).
    - Runs canonicalized `co_refine_1d` once and builds both `comps_all` (`uf_all`, retaining torn stretches so OGC non-intersection continuity holds if a 3rd layer tears mid-simulation) and `comps_closed` (`uf_closed`, excluding torn stretches for `weld_pairs` and runtime redundant-cycle warnings).
    - Emits Part (b) transitive cross-layer endpoint exclusions for every `comps_all` component with `>= 3` sub-edges or `>= 2` parallel links, marks all participating cut endpoints as Scope (ii) `PointKey`s, and runs the unified symmetric 0D+1D branch-keyed `PointKey` union-find (Scope (i) arrangement `junction_vertices` — still empty in `template.rs` until Front 2 — plus Scope (ii) cut nodes).
    - Filters out same-panel triangle edges via `same_panel_triangle` (with `debug_assert!` that both `u` and `w` belong to `candidate_vertices`), subtracts direct `CompiledSeam::contact_exclusions()`, and returns a strictly ascending deduplicated `extra_seam_exclusions`.
    - Computes per-seam `weld_pairs` (`compute_weld_pairs_for_seams`) over `partition ∪ closed_multilayer_spans endpoints`, skipping closed `>= 3`-layer sub-intervals and disambiguating M:N chain joints (right-limit checks `(s, s + δ)`, left-limit checks `(s - δ, s)`).
    - Emits deduplicated active non-sliver closed-cycle warnings on `CompiledGarment.warnings` (replacing the separate `closed_redundant_cycles` helper in `ownership.rs`).
- **Physics & hostile verification (`src/vbd.rs`, `src/garment/seam/exclusions.rs`, `tests/multilayer_seams.rs`):**
  - Added in-crate `vbd::tests::vbd_local_jet_derivatives_match_assembled_multilayer_seam_elements` verifying `VbdSolver::seam_term` 2nd-order `Jet` derivatives match assembled multi-layer `CompiledSeam::elements` gradients and diagonal `3×3` Hessians (`<= 1e-12`).
  - Added in-crate unit tests in `src/garment/seam/exclusions.rs` covering single internal-line branch at junction (Construction 16c), crossing internal lines + 1D overlap unified 0D+1D UF (Constructions 16a/16b), and collinear internal lines Part (b) exclusions + `weld_pairs` (Construction 17a).
  - Added full Spec §5.1–§5.5 physics tests (`physics_5_1`, `physics_5_2`, `physics_5_3`, `physics_5_4`) and all hostile constructions (`hostile_01`–`hostile_32`), including alternating zipper (4 intervals with sub-µm rounding) and plain 3-layer stack closure from separated panels `< 6 mm` with legacy negative controls, 3-consumer OGC parity (`VbdSolver::new`, `sdf_arrange::separate_for_ogc`, `body_comfort::contact_world`), torn 3rd-layer OGC continuity, M:N chain joint right/left limits, 280-seam performance bounds, and zero-regression 10-step bit-identical VBD trajectories on existing 2-layer garments.
- **Updated documentation:** `docs/ogc.md`, `docs/architecture.md`, `docs/sewing-audit.md`, `docs/handoff.md`.
- **Tests & verification (16 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/a2-*.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `tests/multilayer_seams.rs` (`50 passed`), `garment::seam::*` + `vbd::tests::*` (`20 passed`), and desktop binary CPU unit tests `board::` / `sewing_ui::` / `seam_walk::` (`49 passed`, `401 filtered out`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a2-verify.service`, runtime `39m 06s`): `218` suites, `1419` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, character-for-character identical to `v029-base` `71da698`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.
  - Pending: Step 3 (`src/weld.rs` switching to `CompiledSeam::weld_pairs()`, coplanar parametric importer separation) and Step 4 (agent `stack: true`, desktop UI). `CompiledGarment::junction_vertices` stays empty until Front 2 lands.

## v0.2.9 front 3 Step 1 third correction (A1d): canonical order independence, non-sliver cycle filter, and per-piece suppression warnings (`t3/v029-multilayer-seams`) — 16 December 2026

Applied the first commit on top of `a9cb952` (`t3/v029-multilayer-seams`) implementing the owner decisions from the independent review of `a9cb952` without redesigning the co-refinement algorithm or modifying any test from `v029-base` (`71da698`):

- **Order independence by construction (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs`, `src/garment/template.rs`):**
  - Assigned every canonical mesh edge an order-independent `EdgeCanonKey = (panel_id, boundary_name, edge_knot_start)` (taking the minimum across collinear boundaries sharing an edge; never using vertex indices), oriented both sides of every `EdgeLink` canonically (`canon_e0/canon_alpha0` vs `canon_e1/canon_alpha1`, with `canon_alpha0[0] <= canon_alpha0[1]`), and sorted `ExtractedEdgeLinks.links` by `(side_key_0, side_key_1, seam_id, ...)` before propagation.
  - Applied the same canonical edge and link ordering across `co_refine_1d` (overflow checks, queue seed order, adjacency order), `build_1d_components` (global/local sub-interval numbering, mutual link matching, directed `link_edges` orientation, component order), and `component_has_shifted_self_cycle` (BFS root, adjacency order, and Check A/B composition).
  - **Declared limit (`docs/sewing-audit.md`, `docs/architecture.md`):** when several cycles share edges and each individual cycle is within 10 µm, their combined shift across composite multi-cycle paths may be accepted, and ease can amplify it (e.g. 0.90 mm under 100× ease); single cycles above 10 µm remain rejected, and every multi-cycle case yields one deterministic outcome regardless of panel order, seam order, or A/B side orientation.
- **Non-sliver redundant-cycle filter (`src/garment/seam/ownership.rs`, `src/garment/seam/exclusions.rs`):**
  - Applied the same `component_is_non_sliver` filter used by Rule 3 to redundant-cycle extraction in both `validate_ownership` and `closed_redundant_cycles`, removing spurious `redundant_seam_cycle` warnings on alternating zippers with `<= 10 µm` switch-point rounding overlaps while preserving exact single-warning reporting on genuine redundant 3-seam cycles.
- **Per-seam and per-deactivated-piece suppression warnings (`src/garment/seam/audit.rs`):**
  - Kept one `inactive_overlapping_ownership` warning per suppressed seam that would conflict if it became active (`active + [seam]`, including seams both inactive and on a deactivated piece or spanning two deactivated pieces), removed the per-seam cohort logic, and added one `inactive_overlapping_ownership` warning per deactivated piece (`sewing: true`), naming the piece, when reactivating that piece alone (`active + piece_seams`) would fail.
  - **Declared limit (`docs/sewing-audit.md`, `docs/architecture.md`):** reactivating several deactivated pieces simultaneously is not checked by single-piece audit trials (multi-piece reactivation still fails transactionally in authoring).
  - Updated stale doc comment on `CO_REFINE_SNAP_M` in `src/garment/seam/exclusions.rs`.
- **Branch-only test updates (`tests/multilayer_seams.rs`; zero `71da698` tests modified):**
  - Updated `dup_deactivated`, `chain9_deactivated`, and Route B assertions (all added on this branch) from the old per-seam cohort warnings to the approved per-deactivated-piece warning naming the deactivated panel (`dup_deactivated`: `["s0", "s1"]` → `["partner"]`; `chain9_deactivated`: `["ch-7"]` → `["ch-7", "c8"]`; Route B: 2 per-seam warnings → 1 warning naming `panel B`).
  - Added `co_refinement_multi_cycle_order_independence_by_construction` (all A/B swap combinations + 24 random mixed permutations each on Figure-8 16 µm, shared-loop 0.90 mm + `already_present` variant, and 3-loop 24 µm), `alternating_zipper_sub_micrometre_overlap_emits_zero_redundant_cycle_warnings`, and `audit_m2_suppression_warnings_per_seam_and_per_deactivated_piece`.

## v0.2.9 front 3 Step 1 second correction (A1c): sound 10 µm co-refinement tolerance and per-seam suppressed audit warnings (`t3/v029-multilayer-seams`) — 15 December 2026

Applied the second Step 1 correction commit on top of `e6407a8` (`t3/v029-multilayer-seams`) resolving the independent review findings (`B1`, `B2`, `B3`, `M1`, `L1`, `L2`) without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` v1), Rules 1–2, `find_overlapping_edges`, `eps_alpha`, or any test that existed on `v029-base` (`71da698`):

- **Sound 10 µm 1D co-refinement and exact affine holonomy (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs` — fixes B1, B2, B3, L1):**
  - Extended `ExtractedEdgeLinks` with `edge_len_m: BTreeMap<(usize, usize), f64>` (physical rest material length per canonical mesh edge).
  - **No per-hop snapping or mesh-vertex pre-snapping:** `build_initial_cuts` and `co_refine_1d` now keep exact breakpoints deduplicated only by `eps_alpha(e)` (never moving cuts onto existing cuts or mesh vertices within 10 µm). Each `co_refine_1d` trace carries its simple ancestry `(edge, alpha, cumulative_physical_scale)` and stops propagating only when a multi-hop trace closes a simple cycle onto an already-visited edge with total physical round-trip displacement `<= CO_REFINE_SNAP_M` (10 µm) across every edge on the cycle (including scale-projected displacement under ease). Shifted cycles exceeding 10 µm keep propagating until their local step decays to `<= 10 µm` or an edge overflows `MAX_CUTS_PER_EDGE = 4096`.
  - **Symmetric mutual `build_1d_components`:** replaced side-A-only midpoint mapping with symmetric mutual midpoint matching (`link(mid(j_a)) ∈ j_b` and `link^{-1}(mid(j_b)) ∈ j_a`) using the same L1 subtraction comparison form (`a_lo - c0 > eps_a || c1 - a_hi > eps_a` and `c - prev > tol`) as `build_initial_cuts`, storing each sub-interval's exact `[c0, c1]` span (`Component1d::sub_spans`) and directed link edges (`Component1d::link_edges`).
  - **Exact Rule 4 displacement check (`component_has_shifted_self_cycle`) and Rule 3 sliver handling:** on every component with `>= 3` sub-intervals (preserving legitimate 2-node single-seam self-folds), Rule 4 builds a spanning tree and composes exact restricted affine maps (`compose_affine_path`) both between the leftmost sub-interval and every other sub-interval on the same canonical mesh edge (preventing transitive chaining across bystander cuts such as 16 µm separated by 8 µm) and around every non-tree fundamental cycle (checked across all edges of the cycle plus per-node endpoint signed-shift diameter). Rule 3 counts distinct canonical mesh edges per non-sliver component (skipping strict sub-interval slivers `<= 10 µm` while always enforcing the 8-layer cap on full mesh edges, even sub-10 µm edges). `validate_ownership` also filters conflicting seams out of `redundant_cycles` so invalid shifted cycles never emit a spurious `redundant_seam_cycle` warning.
  - Restored `compute_extra_exclusions` (Scope (i) 0D junctions; `junction_vertices` remains empty in Step 1) to use `eps_alpha` consistently.
- **Per-suppressed-seam and per-deactivated-panel audit warnings (`src/garment/seam/audit.rs` — fixes M1):**
  - Replaced single-batch `validate_ownership(&all_inputs)` in `seam::audit::report` with individual trials validating the active seam set plus each suppressed seam alone (so `inactive_overlapping_ownership` means reactivating that seam alone would fail and never blames an innocent inactive seam sharing a component with an unrelated invalid inactive seam), plus per-panel trials for each panel in `deactivated_panels` with `sewing: true` whose non-inactive seam cohort has `>= 2` seams (since reactivating that panel re-enables its cohort together).
- **Branch-only test update (`tests/multilayer_seams.rs`, added in `e6407a8`, zero `71da698` tests modified):**
  - `ownership_inactive_deactivated_and_unzipped_tail_compile_audit_parity` (`dup_both_inactive`):
    - *Before:* expected `assert_suppressed_warns("dup_both_inactive", &dup_both_inactive, &["s0", "s1"])` (consequence of the old batch-validation behavior).
    - *After:* asserts `0` single-seam `inactive_overlapping_ownership` warnings when both duplicate seams are inactive and no conflicting seam is active, and explicitly verifies that reactivating `s0` alone succeeds, reactivating `s1` alone succeeds, and reactivating `["s0", "s1"]` together fails transactionally.
- **New tests (`tests/multilayer_seams.rs` — all five defect reproducer tests verified failing on `e6407a8` before the fix and passing after):**
  - `co_refinement_b1_near_mesh_vertex_and_ease_passes_in_both_orientations` (B1.1a, B1.1b, B1.2, and B1.3 `4.9 µm` vs `10.1 µm` across mesh vertex, in both seam side orientations).
  - `co_refinement_b2_cumulative_round_trip_exceeding_10um_is_rejected` (B2.1a `1.98 mm` eased 3-panel cycle, B2.1b `1.978 mm` `ny=5` variant, B2.2a `63 µm` 7-panel translation cycle on `[0.2, 0.8]`, B2.2b shorter `[0.45, 0.55]` converged variant, and positive `7 µm <= 10 µm` 7-panel cycle control).
  - `co_refinement_b3_no_transitive_chaining_independent_of_panel_order` (`16 µm` overlap with `8 µm` bystander cut across four panel orderings including `[A,B,C,H,Z,T]` and `[B,A,C,H,Z,T]`).
  - `co_refinement_order_independence_across_panel_seam_and_side_permutations` (panel order, seam order, and side A/B flip permutations across all reproducers and existing multilayer tests).
  - `audit_m1_per_suppressed_seam_warnings_do_not_blame_innocent_inactive_seam` (M1 reproducer at `ny=1` and `ny=2`, verifying warning on `s2_bad` only and successful single-seam reactivation of `s3_ok`).
  - `co_refinement_eight_layer_sub_micrometre_cycle_with_mesh_vertices_passes_and_nine_fails` (8-layer `0.25 µm` closed cycle at `ny=2` passes; 9-layer fails Rule 3).
  - `deactivated_panel_with_sewing_false_does_not_suppress_ownership_conflict` (L2: verifies `sewing: false` leaves conflicts fatal in `compile()` and `audit::report()`).
  - Audited all tests added or modified since `71da698` (`tests/multilayer_seams.rs`, `tests/authoring.rs`, `src/garment/seam/{exclusions,ownership}.rs`): zero recorded platform floats, golden hashes, or machine-captured bit patterns; all `to_bits()` comparisons compare legacy vs new results computed in the same run.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/a1c-*.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `tests/multilayer_seams.rs` (`20 passed`), `garment::seam::*` (`15 passed`), and desktop binary CPU unit tests `board::` / `sewing_ui::` / `seam_walk::` (`49 passed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a1c-verify.service`): `218` suites, `1385` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified character-for-character identical to base `71da698` in `~/Developer/wt/logs-v029-f3/base-check-trench.log`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 Step 1 correction (A1b): 10 µm co-refinement snap, inactive/deactivated seam compatibility, and audit parity (`t3/v029-multilayer-seams`) — 15 December 2026

Applied the Step 1 correction commit on top of `0e49720` (`t3/v029-multilayer-seams`) implementing Decisions 1A and 2A without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` v1) or altering any test that existed on `v029-base` (`71da698`):

- **Physical 10 µm co-refinement snap (`src/garment/seam/exclusions.rs`, `src/garment/seam/ownership.rs` — Decision 1A):**
  - Added `CO_REFINE_SNAP_M = 1e-5` (10 µm material rest length, matching `EPS_SNAP_M`) and extended `extract_edge_links` to return `ExtractedEdgeLinks { links, eps_alpha, snap_alpha }`, where `snap_alpha(e) = (CO_REFINE_SNAP_M / edge_len_m).max(eps_alpha(e))` is derived from each canonical mesh edge's rest/material length.
  - Applied `snap_alpha` consistently across `build_initial_cuts` (preserving distinct `0.0` and `1.0` mesh vertices even on sub-10 µm edges), `co_refine_1d` (deterministic snapping where the existing cut wins and ties follow canonical edge/cut order), `build_1d_components` (snapping link endpoints to their nearest cut and checking `c0 < a_lo - snap_a || c1 > a_hi + snap_a` with clamped overlap midpoint), and `compute_extra_exclusions` (Scope (i) cut lookup; `junction_vertices` remains empty in front 3, so existing garments retain zero change).
  - Left `eps_alpha(e)` completely unchanged in Rule 1, Rule 2, and `find_overlapping_edges`.
  - **Behaviour between 10 µm and 1 mm (e.g. 50 µm shift):** shifts strictly above 10 µm do not snap and remain rejected by Rule 4 with exact compile/audit parity:
    - Rejected as `"Transitive seam cycle shifts a boundary onto itself"` when co-refinement converges within `MAX_CUTS_PER_EDGE = 4096` — for example, a 50 µm alternating-zipper overlap, a 50 µm non-contractive translation cycle on a 0.10 m edge (`0.10 / 50e-6 = 2000 < 4096` cuts), or a `0.999` contractive 3-edge cycle on a 0.40 m edge (`L * (1 - r) * r^k = 400 * 0.999^k µm <= 10 µm` at `k = ln(0.025)/ln(0.999) ≈ 3687 < 4096` cuts).
    - Rejected as `"Transitive seam cycle produces unbounded refinement on a boundary edge"` when co-refinement exceeds `MAX_CUTS_PER_EDGE = 4096` before spacing decays to 10 µm — for example, a 50 µm contractive cycle on a 0.40 m edge (`r = 0.999875`, needing `ln(0.2)/ln(0.999875) ≈ 12,875 > 4096` cuts) or a `0.9995` contractive 3-edge cycle on a 0.40 m edge (`L * (1 - r) * r^k = 200 * 0.9995^k µm`; at `k = 4096`, spacing is `200 * 0.9995^4096 ≈ 25.8 µm > 10 µm`, needing `ln(0.05)/ln(0.9995) ≈ 5990 > 4096` cuts).
- **Inactive and deactivated seam compatibility (`src/garment/template.rs`, `src/garment/seam/audit.rs`, `src/garment/seam/ownership.rs` — Decision 2A):**
  - Seams switched off in `template.inactive_seams` and seams touching panels in `template.deactivated_panels` with `sewing: true` are excluded from fatal ownership validation (Rules 1–4) in both `GarmentTemplate::compile_with_mesh_budget` and `seam::audit::report` (covering both exact duplicates and partial overlaps), so documents saved by authoring routes such as deactivating a seam and retargeting it onto an existing pair (`SetSeamsActive` + `SewChain`) or deactivating a panel with `sewing: true` and sewing a duplicate (`prepare_deactivate_edit` + `Sew`) continue to open and compile.
  - When any suppressed seam is present, `seam::audit::report` additionally runs `validate_ownership` over all seams and emits one non-fatal `inactive_overlapping_ownership` entry in `SewingAudit.warnings` per conflicting suppressed seam (never per sub-interval), keeping `SewingAudit.valid == compile().is_ok()`.
  - **Declared audit leniency change vs `v029-base` (`71da698`):** for documents containing an inactive seam or a seam on a panel deactivated with `sewing: true` that overlaps another seam, `71da698`'s `seam::audit::report` marked them `valid = false`, whereas now `seam::audit::report` reports `valid = true` with non-fatal `inactive_overlapping_ownership` warning(s), matching `compile().is_ok()`.
  - **Zippers unchanged:** open (`closed == 0.0`) and partially closed `seam_zippers` still participate over `[0, 1]` in fatal ownership validation in both `compile()` and `audit::report`, identical to `71da698`.
  - **Reactivation remains transactional:** re-enabling a conflicting inactive seam (`Command::SetSeamsActive { active: true }`) or reactivating a deactivated panel (`prepare_deactivate_edit(..., deactivate: false, ...)`) re-runs fatal Rules 1–4, fails with the overlap error, and leaves the document unchanged.
  - **Replacement wording for `docs/spec-multilayer-seams.md` (lives on `t3/v029-multilayer-seams-spec`, not committed on this branch):**
    > Pass 1 — Structural validation (`seam::validate_ownership`): Called identically by both `GarmentTemplate::compile()` and `seam::audit::report()` over `[0, 1]` of all non-suppressed `template.seams` whose `BoundaryCurve`s build cleanly, including open or partially closed `seam_zippers`. Seams in `template.inactive_seams` and seams touching panels in `template.deactivated_panels` with `sewing: true` are excluded from fatal Rules 1–4 so previously saved documents keep opening; `seam::audit::report()` additionally validates all seams together to emit one non-fatal `inactive_overlapping_ownership` warning in `SewingAudit.warnings` per suppressed seam that would conflict if reactivated (keeping `valid == compile().is_ok()`). Reactivating such a seam or panel re-runs Rules 1–4 and fails transactionally. 1D co-refinement (`build_initial_cuts`, `co_refine_1d`, `build_1d_components`) snaps cuts within 10 µm rest material length (`CO_REFINE_SNAP_M = 1e-5`, without changing `eps_alpha` in Rules 1–2 or `find_overlapping_edges`).
- **Review cleanup (`src/garment/seam/ownership.rs`):**
  - Replaced `knots.last().unwrap()` in `sanitized_knots` (`ownership.rs:78`) with a local `prev` variable (zero `.unwrap()` calls in non-test code).
  - Restricted `redundant_cycles` emission in `validate_ownership` to components with `comp.sub_edges.len() >= 3` (and filtered conflicting seams from static cycle warnings in `audit::report`) so Rule 2 parallel duplicate pairs never emit a spurious `redundant_seam_cycle` warning.
- **Branch-only test updates (`tests/multilayer_seams.rs`, both added on this branch in Step 1; zero `71da698` tests modified):**
  - `ownership_shifted_self_cycle_and_cut_overflow_audit_parity`:
    - *Before:* tested `0.999` on `0.40 m` as the sole contractive overflow case expecting `"unbounded refinement"`.
    - *After:* tests `0.9995` on `0.40 m` (`200 * 0.9995^4096 ≈ 25.8 µm > 10 µm`, reaching `10 µm` only at `k ≈ 5990 > 4096`) asserting `"unbounded refinement"` in `compile()` and `valid = false` in `audit::report`, and keeps `0.999` on `0.40 m` (`k ≈ 3687 < 4096`) as a second case asserting `"Transitive seam cycle shifts a boundary onto itself"` with compile/audit parity.
  - `ownership_inactive_deactivated_and_unzipped_tail_compile_audit_parity`:
    - *Before:* asserted `compile().is_err()` and `audit.valid == false` for `dup_inactive`, `dup_both_inactive`, `dup_deactivated`, `chain9_inactive`, `chain9_deactivated`, and `shifted_inactive`.
    - *After:* asserts those six suppressed cases compile `Ok` and audit `valid = true` with the expected `inactive_overlapping_ownership` warning(s), while keeping `dup_zipper_open`, `dup_zipper_tail`, `chain9_zipper`, `shifted_zipper`, and Case D unchanged.
- **New tests (all verified failing on `0e49720` before the fix, passing after):**
  - `tests/multilayer_seams.rs`: `co_refinement_alternating_zipper_sub_micrometre_rounding_passes_at_two_mesh_sizes` (0.25 µm mismatch at `ny = 2` and `ny = 25`), `co_refinement_closed_three_edge_cycle_sub_micrometre_mismatch_compiles_with_one_warning` (0.25 µm mismatch at `ny = [1, 1, 1]` and `[3, 4, 5]`), `co_refinement_shifts_between_10um_and_1mm_and_above_1mm_are_rejected` (1 mm shift and 50 µm zipper/translation/contractive shifts), and `inactive_and_deactivated_duplicate_seams_routes_a_and_b_open_and_block_reactivation` (Routes A and B, full and `[0.6, 1.0]` partial, save/reload, audit warnings, and transactional reactivation failure).
  - `src/garment/seam/exclusions.rs`: `sub_10um_mesh_edge_preserves_distinct_endpoints_in_corefinement`.
- **Known limits (Step 1 scope + recorded limit):**
  - Rule 2 rejects a closed ring whose ends overlap when both ends are sewn to the same partner edge (overlap on one side, touching on the other), as pinned by `tests/sewing_audit.rs:146-169`.
  - Part (b) 1D contact exclusions and Scope (ii) 0D junction feed (Step 2), sub-interval export welding skip and coplanar parametric importer separation (Step 3), and agent `stack: true` / safe desktop `Delete` + `"+ Add layer"` UI (Step 4) remain pending; stacked layers can still stall on OGC contact until Step 2 lands.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/a1b-*.log`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `garment::seam::*` (`15 passed`), `tests/multilayer_seams.rs` (`13 passed`), `tests/authoring.rs` (`12 passed`), `tests/sewing_audit.rs` (`16 passed`), `tests/seams_active.rs` (`2 passed`), `tests/deactivate_layers.rs` (`4 passed`), `tests/sewing_chains.rs` (`3 passed`), and desktop CPU unit tests `board::` / `sewing_ui::` / `seam_walk::` (`49 passed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4` under `systemd-run` unit `fc-v029-a1b-verify`): `218` suites, `1378` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified character-for-character identical to base `71da698` in `~/Developer/wt/v029-base-check`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm, strain p99=3.8% peak=belt-left 12.8% (over30=0.00%), collar-upper=7.2%, speed rms=17.1 max=70.4 cm/s`, `lapel-right 3.9°, 4.6mm out`, `lapel-left 10.1°, 4.0mm out`, `neck_clavicle p95=2.66 kPa, peak_p95=2.66 kPa`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 Step 0 correction: shared-code declaration, old-vs-new VBD parity, sparse triangle adjacency, and `stall_probe` migration (`t3/v029-multilayer-seams`) — 15 December 2026

Applied the four agreed Step 0 review corrections on top of Step 1 (`0c2a2c1`) on `t3/v029-multilayer-seams` without changing serialized formats or weakening any existing test assertion:

- **Shared-code numerical declaration & bit-level measurement (`BoundaryCurve::point_limit` in `src/garment/seam.rs`, introduced in Step 0 `d49b286`):**
  - Exact endpoint snapping (`t <= 0.0 => range[0]`, `t >= 1.0 => range[1]`, and interior clamping to `[range[0], range[1]]`) in `BoundaryCurve::point_limit` is a shared-code numerical change reachable from every seam via `BoundaryCurve::point` / `BoundaryCurve::point_limit`:
    - `StitchPoint::limit` / `StitchPoint::new` -> `CompiledSeam::samples` (consumed by `VbdSolver::new`/`set_garment`, `GpuVbd`, `ReferenceSolver`, `solver_lab::constraints`, `seam_break`, `CompiledSeam::contact_exclusions()`, `CompiledSeam::energy`/`elements`/`integrated_gap_squared`/`validate`) and `CompiledSeam::torn` (consumed by `CompiledSeam::contact_exclusions()`);
    - `CompiledSeam::probes` -> `CompiledSeam::max_gap` (`seam.rs`, `template.rs`, `solver.rs`, `sdf_arrange.rs`, `agent_build.rs`, `agent_ops.rs`, `bin/cloth-fit.rs`, `bin/spec-bench.rs`, `issue_report.rs`) and direct `seam.probes` readers (`agent_build.rs`, `body_comfort.rs`, `render.rs`);
    - `CompiledSeam::pairs` -> `src/weld.rs`, `src/garment/sdf_arrange.rs`, `src/agent_check.rs`;
    - `CompiledSeam::guides` -> `src/atelier/seam_links.rs`, `src/garment/transfer.rs`;
    - `src/garment/seam/audit.rs` (`BoundaryCurve::point(0.)` / `point(1.)` endpoint matching for seam junctions);
    - `src/garment/template.rs` (`seam_folds` midpoint hinge lookup via `a.point(t)` / `b.point(t)`);
    - `src/atelier/sewing_ui.rs` (`curve.point(t)` / `.point(0.)` / `.point(1.)` 2D/3D sewing handles and overlays).
  - **Measured diff vs `v029-base` (`71da698`):** an offline dump comparing every compiled seam's sample weights (`weight_m`), spans, sample terms (vertex IDs and coefficients as `f64::to_bits()`), probes, pairs, guides, and torn points between this branch and `71da698` across all 72 existing garments (all 6 `examples/templates/*.json`, `two_panel_demo`, `presets::basic` Tshirt/Dress, all 7 valid `tests/fixtures/rewrite/*.json`, all 31 `evals/garment-specs/bench.json` specs, and all 25 `garment_spec` style presets — 894 seams total: 892 full-range and 2 partial, 25,433 samples, 13,839 probes, 13,732 pairs, 7,083 guides; 61,053 dumped lines) produced **0 differing lines** (byte-identical outputs, SHA-256 `16be7843149553f7bc74ffb9cfcd7a8d087a7d2370d9a83fda5022931ac25fc4`). Differences occur only on non-dyadic partial ranges with `range[0] > 0.0` (e.g. `[0.07, 0.61]`), where snapping removes a 1-ULP endpoint overshoot (`range[0] + 1.0 * (range[1] - range[0])` vs exact `range[1]`).
- **Real old-vs-new VBD trajectory check (`tests/multilayer_seams.rs`):**
  - Updated `vbd_and_ogc_determinism_match_legacy_exclusions_on_existing_templates` so the second `VbdSolver` replaces its `pub world` with an `OgcWorld` built from `legacy_contact_exclusions(&garment)` using the exact same `set_inert`, `validate_start`, and `directional_bounds = true` settings as `VbdSolver::new`, then asserts bit-identical `x` and `v` after 5 CPU steps on `two-panel.json` and `partial-chain.json` alongside `body_comfort::contact_world` parity.
- **Candidate-only triangle adjacency (`src/garment/seam/exclusions.rs`):**
  - Replaced `build_tri_neighbors`'s `Vec<Vec<usize>>` allocation over all `mesh.uv.len()` vertices (up to 2,000,000 vertices at the front-1 budget) with a single pass over `mesh.triangles` recording only canonical triangle edges `[u.min(w), u.max(w)]` whose endpoints both lie in the qualifying components' `candidate_vertices: HashSet<usize>` (skipping the triangle pass altogether when no component qualifies). Exclusion results are identical; added unit test `build_tri_neighbors_filters_to_candidate_support_vertices_only`.
- **Example consumer migration (`examples/stall_probe.rs`):**
  - Replaced the remaining partial legacy exclusion loop in `examples/stall_probe.rs` with `s.garment.contact_exclusions().collect()`.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/`):**
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), `cargo build --locked --no-default-features -j 10 --example stall_probe` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites: `garment::seam::exclusions::tests::*` (`6 passed, 0 failed`), `tests/multilayer_seams.rs` (`9 passed, 0 failed`, including `existing_garment_contact_exclusions_unchanged` and the old-vs-new `vbd_and_ogc_determinism_match_legacy_exclusions_on_existing_templates`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4`): `218` suites, `1373` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified character-for-character identical to base `71da698` in `~/Developer/wt/v029-base-check`: `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm, max_gap=sleeve-left-front 2.92mm`), `6` ignored. No GPU workloads were run.

## v0.2.9 front 3 Step 1: structural multi-layer seam ownership & sewing audit (`t3/v029-multilayer-seams`) — 15 December 2026

Implemented Step 1 on `t3/v029-multilayer-seams` on top of Step 0 (`d49b286`), allowing multiple `SeamSpec`s to share overlapping intervals on a boundary when joining distinct partner boundaries without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` v1):

- **Shared structural ownership validator (`src/garment/seam.rs`, `src/garment/seam/ownership.rs`, `src/garment/seam/exclusions.rs`, `src/garment/template.rs`, `src/garment/seam/audit.rs`, `docs/architecture.md`, `docs/documents-and-sewing.md`, `docs/sewing-audit.md`):**
  - Exported `MAX_LAYERS_PER_POINT = 8` and `MAX_CUTS_PER_EDGE = 4096` from `garment::seam` and added `garment::seam::ownership` (`validate_ownership`, `closed_redundant_cycles`, `format_redundant_cycle_warning`, `BoundaryKey`, `boundary_key`, `OwnershipSeam`) shared identically by `GarmentTemplate::compile_with_mesh_budget` and `seam::audit::report` over the full `[0, 1]` authored parameter span of every seam whose `BoundaryCurve`s build cleanly (including `inactive_seams`, `deactivated_panels` with `sewing: true`, and unzipped `seam_zippers` tails).
  - Enforced the four structural rules: (1) no intra-seam self-overlap on the same authored boundary or compiled canonical mesh edge; (2) no two distinct seams pairing the same corresponding boundary pair (Level 1 exact leaf-pair correspondence, not Cartesian product) or compiled canonical mesh-edge pair (Level 2 with knot-span-scaled `eps_alpha(e)`) with overlapping intervals on either side; (3) at most `MAX_LAYERS_PER_POINT = 8` distinct cloth layers transitively sewn together at any 1D seam point (with an $O(M \log M)$ per-boundary fast pre-filter); and (4) no transitive shifted self-cycles (`comp.sub_edges.len() >= 3` with duplicate canonical mesh edge, preserving legitimate single-seam self-folds on disjoint halves of an edge) and bounded 1D co-refinement (`MAX_CUTS_PER_EDGE = 4096`), classifying cut-budget overflow as an `overlapping_ownership` conflict (`SewingAudit.valid = false`, never `Err`) for exact compile/audit validity parity.
  - Added the shared 1D co-refinement core (`find_overlapping_edges`, `CorefinedCuts`, `co_refine_1d`, `Component1d`, `build_1d_components`, `extract_cycle_seam_sets`) and `EdgeLink.closed` in `src/garment/seam/exclusions.rs`.
  - Allowed redundant unshifted seam cycles over distinct boundaries with a single deduplicated non-fatal warning (`"Redundant seam cycle (<ids>) adds stiffness; star topology is recommended"`): emitted into `CompiledGarment.warnings` for active closed cycles (omitting torn stretches, inactive seams, deactivated-sewing panels, and unzipped zipper tails) and into `SewingAudit.warnings` (`code: "redundant_seam_cycle"`, `#[serde(skip_serializing_if = "Vec::is_empty")]`, keeping `SewingAudit.valid = true`) for static authored cycles over `[0, 1]`.
- **Approved existing test update (`tests/authoring.rs`, `seams_survive_remeshing_and_panel_deletion_removes_references`):**
  - *Before:* after sewing `a.edge_1` to `b.edge_1`, asserted `authoring::apply(&edit.template, Command::Sew { a: edge(&a, "edge_1"), b: edge(&b, "edge_2"), reverse: true, ease: true }).is_err()`, then removed panel `a` from `&edit.template`.
  - *After:* asserts that sewing `a.edge_1` to `b.edge_1` a second time fails with the exact Rule 2 error `format!("Overlapping seam ownership on {a} / edge:edge_1")`; asserts that sewing `a.edge_1` to `b.edge_2` now compiles with two active seams (`stacked.template.seams.len() == 2`, `stacked.garment.seams.len() == 2`); and asserts that removing panel `a` from `&stacked.template` leaves zero seams and one panel. No other existing test assertion changed.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/`):**
  - Added 5 in-crate unit tests in `src/garment/seam/ownership.rs` (`garment::seam::ownership::tests::*`, `5 passed, 0 failed`) covering collinear internal lines sewn to distinct partners vs. same partner / self-sewn / intra-side overlap, `eps_alpha(e)` scaling on short refined edges, global 8-vs-9-layer collinear cap, and single-seam self-folds coexisting with unrelated 3-layer stacks.
  - Added 7 integration tests in `tests/multilayer_seams.rs` (`9 passed, 0 failed` total including Step 0 tests) covering 3-layer stars and partial overlaps, M:N chain exact leaf-pair stretches, self-overlap and same-pair either-side rejection, 8-vs-9/10-layer stars and chains, shifted self-cycles and `MAX_CUTS_PER_EDGE` audit parity, inactive/deactivated/unzipped-tail compile/audit parity and re-activation, and deduplicated redundant-cycle warnings with torn/inactive handling.
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Targeted suites (all `0 failed`): `garment::seam::*` (`13 passed`), `tests/authoring.rs` (`12 passed`), `tests/multilayer_seams.rs` (`9 passed`), `tests/garment.rs` (`12 passed`), `tests/sewing_chains.rs` (`3 passed`), `tests/sewing_audit.rs` (`16 passed`), `tests/deactivate_layers.rs` (`4 passed`), `tests/seams_active.rs` (`2 passed`), and desktop CPU unit tests `board::` / `sewing_ui::` / `seam_walk::` (`49 passed`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4`): `218` suites, `1372` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified bit-for-bit identical on base `71da698` in `~/Developer/wt/v029-base-check` with `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm`), `6` ignored. No GPU workloads were run.
- **Limits (Step 1 scope):**
  - Part (b) 1D contact exclusions and Scope (ii) 0D junction feed (Step 2), sub-interval export welding skip and coplanar parametric importer separation (Step 3), and agent `stack: true` / safe desktop `Delete` + `"+ Add layer"` UI (Step 4) are not yet wired; stacked layers can still stall on OGC contact until Step 2 lands.

## v0.2.9 front 3 Step 0: shared compiler-owned contact-exclusion API (`t3/v029-multilayer-seams`) — 15 December 2026

Implemented Step 0 on `t3/v029-multilayer-seams` from `v029-base` (`71da698`) without changing serialized formats (`Project` v1, `GarmentTemplate` v2, `FittingProject` v1, `.fcraft` v1), ownership validation, or cloth physics on any existing garment:

- **Unified compiler-owned contact-exclusion API (`src/garment/template.rs`, `src/garment/seam.rs`, `src/garment/seam/exclusions.rs`, `docs/ogc.md`, `docs/architecture.md`):**
  - Added `CompiledGarment::junction_vertices: BTreeSet<usize>` (initialized empty and always empty in Step 0 until planar arrangement populates it), `CompiledGarment::extra_seam_exclusions: Vec<[usize; 2]>`, and `CompiledGarment::contact_exclusions(&self) -> impl Iterator<Item = [usize; 2]> + '_` returning deduplicated, canonically ordered (`u < v`) local vertex-pair exclusions chaining direct `CompiledSeam::contact_exclusions()` with `extra_seam_exclusions`.
  - Exposed crate-internal `BoundaryCurve` helpers (`leaves()` with `CurveLeaf`, `joints()`, `point_limit()`, and `seam::interpolate`) plus `CompiledSeam::compile_until_ref` so `GarmentTemplate::compile_with_mesh_budget` avoids cloning boundary curves, and added exact `0.0`/`1.0` leaf endpoint snapping in `BoundaryCurve::point_limit` to prevent 1-ULP overshoot on partial ranges.
  - Added `src/garment/seam/exclusions.rs` with `ActiveSeamCurve`, `extract_edge_links` (preserving torn stretches and zipper `until`), knot-span-scaled `eps_alpha(e) = (1e-12 / min_delta_k(e)).min(1e-4)`, `has_any_edge_overlap`, and the pure crate-internal Scope (i) 0D `PointKey` union-find (`compute_extra_exclusions`) accepting `junction_vertices: &BTreeSet<usize>`, gated on `junction_vertices` + at least one incident sewn internal-line branch (`on_internal_line`), branch-keyed by `(seam_idx, is_b, leaf_idx, limit_side)`, and filtered against `mesh.triangles` (never emitting same-panel triangle edges) and direct seam exclusions.
- **Consumer migrations (`src/vbd.rs`, `src/garment/sdf_arrange.rs`, `src/body_comfort.rs`):**
  - Migrated all three production OGC exclusion consumers (`VbdSolver::new`, `sdf_arrange::ExcludedPairs::from_garment`, and `body_comfort::contact_world`) from duplicated per-sample + `CompiledSeam::contact_exclusions()` loops to `garment.contact_exclusions()`.
- **Tests & verification (15 December 2026, Omarchy Linux x86-64, CPU only, `-j 10`, `RAYON_NUM_THREADS=2`, `--test-threads=4`, logs in `~/Developer/wt/logs-v029-f3/`):**
  - Added 5 in-crate unit tests in `src/garment/seam/exclusions.rs` (`garment::seam::exclusions::tests::*`, `5 passed, 0 failed`) exercising synthetic Scope (i) M:N junction emission, same-triangle non-emission on coarse straddling partner edges, unsewn internal lines on ordinary corners emitting nothing, abutting partial seams on a short refined edge (`Δk = 5e-5 < 1e-4` with `0.5e-12` rounding), and torn-stretch continuity / zipper `until` cutoff.
  - Added `tests/multilayer_seams.rs` (`2 passed, 0 failed`): `existing_garment_contact_exclusions_unchanged` (verifying `extra_seam_exclusions.is_empty()` and exact set equality against a test-only copy of the legacy exclusion loop across all 6 `examples/templates/*.json`, all 7 valid `tests/fixtures/rewrite/*.json`, built-in presets, all 31 `evals/garment-specs/bench.json` specs, all 25 `garment_spec` style words, and synthetic abutting-partial-vertex / refined-mid-edge / M:N chain / `seam_tears` / `seam_zippers` / `inactive_seams` / unsewn-internal-line-near-corner cases) and `vbd_and_ogc_determinism_match_legacy_exclusions_on_existing_templates` (proving identical exclusion sets and bit-identical `OgcWorld::detect` contacts/radii and 5-step CPU `VbdSolver` trajectories, plus `body_comfort::contact_world` parity).
  - Passed: `cargo fmt --all -- --check` (exit `0`), `cargo build --locked -j 10` (exit `0`), `cargo clippy --locked --no-default-features --all-targets -j 10 -- -D warnings` (exit `0`), `cargo clippy --locked --all-targets -j 10 -- -D warnings` (exit `0`), all six `cloth-template validate` fixtures (`two-panel`, `local-ease`, `tshirt`, `dress`, `curved-panels`, `partial-chain`, exit `0`).
  - Full CPU test suite (`cargo test --locked --no-default-features -j 10 --no-fail-fast -- --test-threads=4`): `218` suites, `1360` passed, `1` failed (`garment_spec_tailoring::trench_closes_seams_and_holds_collar_on_man_medium`, verified identical on base `71da698` in `~/Developer/wt/v029-base-check` with `collar_drop=39.6mm, wings=(35.9,37.5)mm, notch=(9.5,17.4)mm`), `6` ignored. No GPU workloads were run.
- **Limits (Step 0 scope):**
  - `CompiledGarment::junction_vertices` remains empty until planar arrangement populates it; multi-layer ownership relaxation (Step 1), Part (b) 1D shared-stretch co-refinement & Scope (ii) exclusions (Step 2), sub-interval `weld_pairs` & coplanar importer separation (Step 3), and agent/UI stacking support (Step 4) are not part of Step 0.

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
  - Combined check of the size limits and this fix on the Mac (`71da698`, CPU, `-j 2`, 15 December 2026): fmt, both clippy runs, six templates and the desktop build pass; CPU suite `217` suites, `1354` passed, `0` failed, `6` ignored; desktop binary tests `453` passed, `0` failed, `2` ignored. The window was not opened.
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
