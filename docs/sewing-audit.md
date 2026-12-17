# Authored sewing audit

`cloth-template audit-sewing` inspects a template without running a simulation,
opening a window or initializing a GPU. It reports authored material lengths,
not the distance between draped surfaces. This is a construction diagnostic,
not a fit-quality score or a guarantee that a garment will settle.

```powershell
cargo run --locked --no-default-features -j 2 --bin cloth-template -- audit-sewing examples/templates/two-panel.json
```

The default input is **GarmentTemplate JSON**, such as the exported
`template.json`. To inspect an editor save directly, use
`cloth-template audit-sewing --project path/to/Garment.clothcraft`.
This reads the template embedded in fitting-project v1 JSON; it does not load
the avatar asset, simulate, or validate/reuse the draped state. The report is
not a full project validation. Other project versions are rejected.
Input JSON is
parsed directly rather than through the normal compile-on-load function, so
an invalid seam does not hide all subsequent diagnostics.

The command writes a versioned JSON report to stdout. It exits successfully
only when `valid` is true. Invalid sewing still produces the report, then
returns a nonzero exit status and a short message on stderr. Malformed JSON,
invalid material geometry or more than 4,096 seams are fatal: no partial
geometry report is promised. The command never saves or repairs its input.

## Reading the report

- `geometry_basis` is `compiled_material_rest_boundaries`. Lengths are in
  metres and use the same sampled rest boundary as the compiler, not an
  analytic Bézier integral or the current 3D shape.
- `seams` follows document order. Stable seam/panel/edge IDs identify authored
  objects; `seam_index` disambiguates invalid duplicate seam IDs within this
  report. It is not a persistent mesh index.
- `a` and `b` list original chain segments, including normalized boundary
  ranges and segment reversals. `reverse_b` reverses the complete B chain,
  exactly as in the compiler. Named edges take precedence over rectangle sides.
- `lengths_m` and `difference_m` are available when both sides resolve.
  The signed difference is **B minus A**. A missing side does not erase the
  lengths of other valid segments. Non-finite input ranges appear as null
  with an error; null never means the whole boundary.
- `intervals` follows the authored monotone correspondence knots, including
  implicit endpoints. Each interval reports its two rest lengths and whether
  it requires easing under the compiler's relative tolerance (`1e-8`). Two
  equal total lengths can still require local easing. `allow_ease` remains
  the original explicit policy; the audit does not enable it in the document.
- Seam-level `errors` cover ID, correspondence and ownership problems;
  segment-level `errors` identify references and ranges that cannot resolve.
  Error codes are machine-readable; messages give context. They are not
  localized. A bad seam does not prevent other seams from being inspected.

`valid` means that this audit found no authored-sewing error on the compiled
geometry. It says nothing about initial intersections, convergence, fabric
calibration or simulation performance. Successful compiler correspondence
does not make unequal-length sewing a physical gathering model.

## Junctions and overlapping ownership

`junctions` lists exact coincident **material endpoints on the same panel**
that belong to at least two distinct seam records. The degree counts distinct
seam records, not segment ends: two adjacent segments of one chain do not
inflate the degree. Endpoints retain side, segment and boundary parameters;
no vertex or triangle indices are serialized.

This is endpoint incidence, not a graph of physical contacts. It does not
detect interior crossings, merge nearby coordinates, join different panels
because their 3D positions happen to coincide, or infer seam junctions through
the opposite side of a correspondence. Exact floating-point coordinate
equality is intentional; near-coincident endpoints can remain separate.
High degree is informational, not automatically an error.

Ownership checks share `garment::seam::validate_ownership` with the compiler
over the full `[0, 1]` authored span of every active seam and zipper seam whose
boundary curves build cleanly (including open or partially closed
`seam_zippers`, as on earlier builds). Seams switched off in `inactive_seams`
and seams touching panels deactivated with `sewing: true` are left out of the
fatal ownership rules (Rules 1–4) in both the compiler and `audit::report` so
previously saved documents keep opening; `audit::report` validates each
suppressed seam individually against the active set (emitting one non-fatal
`inactive_overlapping_ownership` entry in `SewingAudit.warnings` per suppressed
seam that would conflict if it became active, including seams that are both
inactive and on a deactivated piece or span two deactivated pieces), plus one
non-fatal `inactive_overlapping_ownership` warning per deactivated piece
(`sewing: true`), naming the piece, when reactivating that piece alone (active
seams plus the seams that piece's reactivation would activate) would fail,
without turning `valid` false. Top-level `valid` reflects compiled material
geometry, active Rules 1–4 ownership, and references/chains/correspondence on
active seams, agreeing with `template.compile().is_ok()` on suppressed or open
seams: when a seam is switched off (`inactive_seams`), on a deactivated piece
(`deactivated_panels` with `sewing: true`), or fully open (`SeamZipper` with
`closed <= 1e-9`) and its sides have unequal lengths (`allow_ease: false`) or
correspondence that would fail if turned back on or closed, `valid` stays
`true` (matching `template.compile()`) and `audit::report` emits one
deduplicated non-fatal `inactive_invalid_correspondence` warning naming the
seam and both lengths. Likewise, when a suppressed or fully open seam has an
`invalid_reference` or `invalid_chain` segment error (such as a missing panel
or boundary, degenerate/inverted/non-finite range, or missing named edge on a
v2 polygon), per-segment `errors` retain the diagnostic details while top-level
`valid` stays `true` (matching `template.compile()`) and `audit::report` emits
at most one deduplicated non-fatal `inactive_invalid_reference` warning per
seam naming the seam and the reference/chain failure; `too_many_segments`
(`>= 128` tail segments) and named edges on v1 templates remain fatal even when
inactive, matching `template.compile()`. (An active seam with
`seam_tears = [[0.0, 1.0]]` and `closed > 1e-9` still runs correspondence in
`template.compile()`, so both `compile()` and `audit::report` reject it when
`!allow_ease` lengths differ.)
One inherited exception remains where `valid` and `template.compile().is_ok()`
can differ: unknown seam IDs or out-of-range/non-finite values in seam
simulation maps (`seam_zippers`, `seam_folds`, `seam_tears`, `seam_strengths`,
`inactive_seams`) fail `template.compile()` (`Err`) while `audit::report`
strips those maps when building geometry and still reports `valid = true`.
Declared limit: reactivating several
deactivated pieces simultaneously is not checked by single-piece audit trials,
although multi-piece reactivation still fails transactionally in authoring.
Multiple active seams may share an overlapping boundary interval when joining
distinct partner boundaries, subject to four structural rules:

1. No intra-seam self-overlap on the same boundary or canonical compiled mesh
   edge.
2. No two distinct seams joining the same corresponding boundary pair (Level 1
   exact leaf-pair correspondence) or canonical compiled mesh-edge pair (Level 2
   preserving the whole-boundary `1e-12` touching slack mapped onto each edge
   without clamping below it on micro-edges and absorbing edge-local ULP
   rounding) with overlapping intervals on either side; touching intervals
   remain allowed. (Known limit: a closed ring whose ends overlap when both ends
   are sewn to the same partner edge — overlap on one side, touching on the
   other — is rejected by Rule 2, matching `tests/sewing_audit.rs:146-169`.)
3. At most 8 distinct cloth layers (`MAX_LAYERS_PER_POINT = 8`) transitively
   sewn together at any 1D seam point (with an $O(M \log M)$ per-boundary fast
   pre-filter). Contiguous `> 8`-layer stretches are measured whole across
   notches, zippers, tears, abutting sub-seams, and shared mesh vertices before
   applying the `<= 10 µm` sliver exemption. (Known limit: the local
   per-boundary pre-filter for `> 8` seams on one boundary, `>= 10` layers,
   checks `1e-12` parameter span before `10 µm` physical sliver merging;
   `compile` and `audit` agree.)
4. No shifted self-cycles and bounded 1D co-refinement
   (`MAX_CUTS_PER_EDGE = 4096`), checked over both the structural `[0, 1]` span
   and runtime partial-zipper / tear breakpoints (isolating already-conflicting
   seams so an unrelated boundary conflict never masks independent runtime
   cut-budget overflow diagnostics or suppressed reactivation trials) so runtime
   cut-budget overflow never silently drops multi-layer protection. Before propagation, links and starting cuts are
   placed in a canonical order keyed by `(panel_id, boundary_key, position along
   the boundary, seam_id)` with the two sides of every link oriented canonically
   (never ordered by mesh vertex indices), and the same canonical order drives
   `co_refine_1d`, `build_1d_components`, and `component_has_shifted_self_cycle`
   (BFS root and adjacency order), guaranteeing identical outcomes regardless of
   panel order, seam order, or A/B side orientation. Co-refinement propagates
   exact breakpoints (deduplicated only by `eps_alpha(e)`, never moving cuts per
   hop or snapping them onto mesh vertices) while tracking each trace's ancestry
   and physical scale, stopping a trace when a simple cycle closes with total
   physical round-trip displacement within `CO_REFINE_SNAP_LIMIT_M` (`10 µm + 1 pm`
   rounding window; `CO_REFINE_SNAP_M = 1e-5` plus `1e-12 m` slack) across every
   edge on the cycle. `build_1d_components` matches sub-intervals symmetrically
   via mutual midpoint inclusion, and Rule 4 checks exact composed affine
   displacements (both between sub-intervals on the same canonical mesh edge and
   around fundamental cycles in each component) against the same `10 µm + 1 pm`
   window (while non-sliver width checks, cut deduplication, and `eps_alpha` in
   Rules 1–2 remain unchanged at `CO_REFINE_SNAP_M = 10 µm` / `eps_alpha`).
   Any single cycle with a total shift strictly above `10 µm + 1 pm` — even when
   built from multiple hops below 10 µm, amplified by ease, or separated by
   intermediate bystander cuts — is rejected deterministically either as a
   shifted self-cycle or as unbounded refinement when exceeding
   `MAX_CUTS_PER_EDGE`. Declared limit: when several cycles share edges and each
   individual cycle is within `10 µm + 1 pm`, their combined shift across
   composite multi-cycle paths (including accumulated displacements landing
   within `1 pm` above `10 µm`) may be accepted, and ease can amplify that
   combined shift (up to sub-millimetre scale, e.g. 0.90 mm under 100× ease);
   the accept/reject outcome is still deterministic and independent of panel
   order, seam order, and A/B orientation. Cut-budget overflow is classified as
   an `overlapping_ownership` conflict (`valid = false`) with the exact same
   seam-naming message as the compiler, never a fatal audit error, preserving
   compiler/audit ownership-validity parity.

Diagnostics are deduplicated to at most one `overlapping_ownership` entry per
`(seam_index, boundary)` rather than enumerating conflicting pairs. Redundant
unshifted seam cycles over distinct boundaries on non-sliver stretches (applying
the same `> 10 µm` / full-edge non-sliver filter as Rule 3 so sub-10 µm
transition-point overlaps do not emit false cycle advisories) are allowed and
emit one deduplicated `redundant_seam_cycle` advisory in `SewingAudit.warnings`
(omitted from JSON when empty) without flipping `valid`. Cycles that would only
close upon reactivating an inactive seam or deactivated panel (`sewing: true`)
are reported under the distinct hypothetical warning code
`inactive_redundant_seam_cycle` (naming the suppressed seam or panel) so they
never pollute active `redundant_seam_cycle` warnings. Multi-layer contact
exclusions are exposed through `CompiledGarment::contact_exclusions()` (chaining
direct seam exclusions with `CompiledGarment::extra_seam_exclusions` from Part (b)
1D co-refinement and the unified 0D+1D `PointKey` union-find, with
`junction_vertices` empty until Front 2 lands), alongside per-seam sub-interval
`CompiledSeam.weld_pairs` (skipping closed `>= 3`-layer stretches symmetrically
from both seam sides—including `<= 10 µm` cycle-stop slivers inside a
`>= 3`-layer stretch—and isolated torn endpoints on multi-layer seams while
keeping 2-layer seams at `None`) and
active closed-cycle warnings on `CompiledGarment.warnings`. `src/weld.rs`
consumes `CompiledSeam::weld_pairs()` so 2-layer stretches weld cleanly while
`>= 3`-layer stretches stay unwelded and add no non-manifold edges (non-manifold
$N$-way export welding is deferred; two pre-existing `weld::weld` exceptions
remain unchanged: a sewn internal line gives a two-sided edge with 3–4 incident
faces, and multi-piece corners with very short unsewn mesh edges can give edges
with 3–4 incident faces), and `garment::spec_json_import` separates positive-area
coplanar overlaps within multi-layer stacks in `Panel.placement.translation`
(`ImportOptions.separate_coplanar_stacks_m`, default `0.004` m, `0.0` disables,
leaving `Mesh.uv` and non-multi-layer imports untouched). Agent `sew` keeps
`stack: false` by default (requiring `stack: true` to overlap an existing seam),
the desktop UI leaves `selection.seam` unset on stacked boundaries so `Delete`
blocks instead of silently deleting the first seam (with `+ Add layer` and
`Shift+click` in `Tool::Sew` for adding layers; extended 2D visuals remain
deferred), and `.fcraft` stays `format_version: 1` / `min_reader_version: 1`
with stale-cache invalidation when a layer is added or removed.

## Implementation and validation

The original Rust implementation is in `garment::seam::audit`. Material
geometry is compiled once from a temporary copy without seams. Boundary
resolution uses the compiler's boundary maps and `BoundaryCurve`; trimming,
chain reversal and knot validation use `BoundaryCurve::concatenate` and
`CompiledSeam::compile`. To measure intervals even when explicit easing is
missing, a local seam copy permits easing solely for correspondence inspection.
Neither the source template nor any compiled solver state is modified.

The library and command are CPU-only. UI integration is not included in this
slice. EXO-SEW-001 is tracked on [issue #19](https://github.com/erythrofr/ClothCraft/issues/19).
No EXO implementation or asset was copied. Tests in `tests/sewing_audit.rs`
exercise compiler agreement, local easing, invalid input, ownership, material
endpoint incidence, deterministic output and the real CLI's error exit path.

Validation on 23 October 2026: 15 audit tests, 12 garment tests and 3 sewing-chain
tests passed with graphics disabled and two test threads. These include 36
compiler-policy combinations, curved boundaries, dense ownership conflicts,
and project input without an avatar asset. Targeted Clippy with warnings
denied, formatting checks and the CPU release build of `cloth-template` passed.
The baseline complete CPU suite passed 311 tests before this addition. This
is not native UI acceptance or a solver performance benchmark.
