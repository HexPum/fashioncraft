# Pattern meshing: constrained Delaunay

`src/garment/meshing.rs` wraps **Spade 2.15.1**, pinned in Cargo. The pattern remains the rest configuration in metres. The mesh is a rebuildable cache; seams continue to reference boundary names and coordinates, never indices.

## Settings

In `panel.polygon.meshing`:

```json
{
  "target_edge_m": 0.025,
  "anisotropy": 1.0,
  "axis_degrees": 0.0,
  "min_angle_degrees": 25.0,
  "max_vertices": 20000
}
```

Isotropic mode uses `anisotropy = 1`. A value of 2 allows twice the size **along the specified axis**, retaining target size perpendicular to it. This axis controls geometric resolution, not grain direction or physical fabric properties.

The constant transform is `q = (dot(p,a)/(h*r), dot(p,b)/h)`, where `a,b` are rotated axes, `h` is target size and `r` the ratio. Triangulation and angle checks occur in this metric space; exported UVs return to metres. Anisotropy is global per panel, not yet a spatial field adapting to curvature or stress.

`target_edge_m` is a nominal equilateral size, **not a strict bound on every edge**. The checked bound is `metric area <= sqrt(3)/4`. The default requested angle is 25° in metric space. Acute contour angles may prevent satisfying that angle bound; actual values are reported. Euclidean angles can be smaller in anisotropic mode.

## Pipeline

1. Validate a simple positively oriented outer contour and unique names; also validate clockwise holes and disjoint internal lines when present.
2. Sample boundaries by metric length and insert them as constraints.
3. Refine Delaunay with Steiner points, an area bound and target angle. Boundary edges may subdivide.
4. Check actual areas. If needed, add centers of oversized faces and repeat, for at most eight passes within a global vertex budget.
5. Remove exterior faces, reconstruct ordered boundary chains and compile masses, elements and seams from UVs.

Exhausting the budget produces an explicit error, never a silently incomplete mesh. Fitting caches carry a template/UV/triangle signature: a mesh change invalidates saved positions.

Across an entire `GarmentTemplate`, `compile()` also enforces garment-wide total budgets so lifting per-count caps (up to 1,024 panels, 256 holes/panel, 512 internal lines/panel) cannot be abused by hostile files:

- **250,000 total sample points** (`MAX_TOTAL_SAMPLE_POINTS`) across all outer contours, holes and internal lines.
- **2,000,000 compiled vertices** (`MAX_TOTAL_VERTICES`) and **4,000,000 compiled triangles** (`MAX_TOTAL_TRIANGLES`), checked both **before meshing** via a conservative lower bound from each panel's net material area, metric constraint spacing and `target_edge_m`/`anisotropy`/`quads` density, and **cumulatively** as each panel finishes meshing. Exceeding either budget fails immediately with an actionable error: single-panel pre-mesh overflows name only that panel, garment-wide pre-mesh overflows name the top 3 dominating panels across the garment, and post-meshing cumulative overflows rank the top 3 panels among those meshed up to and including the failing panel.

With `holes`/`lines`, a temporary frame two metric units away separates the convex hull from cloth constraints, avoiding near-zero angles from rounding. After refinement, faces outside material and frame vertices are removed. An internal line retains cloth on both sides and produces a named chain usable by sewing. Refinement may waste work in empty regions and exhaust the budget; it fails explicitly. Historical inputs without holes/lines retain the previous path. See [drafting-tools.md](drafting-tools.md) and `tests/drafting_tools.rs`.

Legacy `subdivisions` remains accepted (0..4). Without explicit settings, it now maps to `h = 0.1 / 2^subdivisions` m. New examples store `meshing` explicitly. The template remains v2; rectangular v1 is unchanged.

## Planar arrangement and mesher integration (`src/garment/planar_arrangement.rs`, `domain.rs`, `meshing.rs`, `polygon.rs`, `grading/apply.rs`)

`src/garment/planar_arrangement.rs` (named separately from the existing 3D avatar-landmark module `src/garment/arrangement.rs`) implements the deterministic material-space planar straight-line graph (PSLG) stage for crossing/touching internal lines and edge-sharing closed internal shapes, wired into validation, meshing, and curved-outline grading:

- **Determinism and grid safety:** sorted-bucket `VertexGrid` and `EdgeGrid` backed by `BTreeMap` (zero `HashMap` iteration), canonical representative keys, permutation-/reversal-invariant exact intersection coordinates, and `i128`/saturating span guards with capped cell-iteration fallbacks for huge coordinate spans or query radii.
- **Immutability and priority:** `Outer` (3) > `Hole` (2) > `Line` (1). `Outer` and `Hole` vertices never move or merge with each other, and `Outer`/`Hole` edges are never bent. `EXACT_COINCIDENCE_M = 1e-12 m` is the single exact-touch tolerance used uniformly across pre-pass immovable deduplication, Step 2's skip guard, Step 3's explicit vertex-on-segment touch and collinear-split checks, and post-pass zero-crossing verification (so disjoint curved lines or parallel holes separated by `> 1e-12 m`, e.g. `0.5 nm`, stay untouched). Only un-snapped authored `Line` anchors may snap in Steps 1–2 within `EPS_SNAP_M = 10 µm` (strictly positive near-misses `> 1e-12 m`, skipping vertices already lying on an edge or whose neighbour lies on or closer to the target edge, maintaining merged `cluster_sources` and re-checking polyline simplicity against updated vertices as Step 2 snaps commit, with one canonical target per vertex). Interior curve samples and derived crossing vertices never snap in Steps 1–2 or `Line`-to-`Line`; an interior curve sample may project at most once in Step 3 onto a nearly collinear higher-priority `Outer` or `Hole` supporting segment within `EPS_SNAP_M` (including `perp == 0.0` exact boundary sharing).
- **Convergence and validation:** bounded `<= 8`-pass snap-and-split loop with acyclic root-resolved vertex remapping (and defensive cycle detection in `apply_vertex_remap`), explicit physical `<= 1e-12 m` vertex-on-segment interior splitting in Step 3 (keeping `perp == 0.0` exact touches un-snapped and immovable vertices unmoved on `Line` splits), `EPS_MERGE_M = 0.1 µm` crossing binding/clustering (never binding crossings to earlier-pass derived crossings, curve samples, or third-feature vertices beyond `0.1 µm`), an explicit non-convergence error and post-pass sorted-`EdgeGrid` zero-crossing verification rejecting proper crossings, collinear overlaps (`<= 1e-12 m`), and unsplit physical `<= 1e-12 m` touches; early `max_vertices` guard; minimum junction-angle floor of `2.0°` in material space and `1.0°` in metric space enforced only on incident edge pairs where at least one constraint is an internal line (open line or closed internal shape — outline corners and same-hole corners are existing material geometry and are never rejected by the floor), naming both semantic boundary/line IDs and the measured angle; and unrefined-CDT region/manifold validation on post-arrangement cycles (`outer_cycle`, `hole_cycles`) rejecting hole overlaps/nesting/shared edges/pinch vertices and lines leaving material while allowing touching, crossing, and edge-sharing closed internal shapes.
- **Validation parity and legacy fast path:** `domain::validate_and_arrange_raw` validates `MeshingSettings`, reserved outer edge names (uniqueness and `name_ok`), and the outer contour (finite, `>= 3` points, no `< 1 µm` segment, scale-invariant normalized `1e-9` sine check for `180°` double-backs in `domain::simple`, `area > 1e-8`) before returning any `ValidatedDomain::{LegacyDisjoint, LegacyDisjointWithFallback { outer_segment_names }, Arranged(PlanarArrangement)}`. `PolygonPattern::validate_for_build` / `validate_geometry`, `grading::apply::check` (which delegates to `validate_for_build` while keeping `"the outline turns inside out"` first when `area <= 0`), `PolygonPattern::build` (caching `ValidatedDomain` in `ValidatedOutline`), `domain::validate` (preserving empty-outer compatibility), and `meshing::triangulate_domain` (including boundary-only inputs) all share this validation. Semantic outer edge names (`poly.edges`) stay reserved against duplicate hole/line IDs and supply per-chord names so synthetic `"@part_i_j"` labels never leak into errors or outputs. Every panel valid under the historical disjointness predicate (`eps = 1e-12 m`) passes validation identically to v0.2.8 / `71da698` and runs the unmodified legacy triangulation path bit-identically; on `LegacyDisjointWithFallback` (`<= 10 µm` near-miss), the arrangement is built lazily only if legacy triangulation fails or produces a degenerate `<= 1e-14 m²` triangle, surfacing the arrangement's error if that fails too.
- **Mesher integration and `junction_vertices`:** On the arrangement path, `meshing.rs` inserts atomic PSLG edges with defensive `can_add_constraint` error checks (never panicking), uses the same refinement protection next to narrow outline/hole corners as the legacy hole/line path (2-metric-unit external frame, Spade 2.15.1 `RefinementParameters` native small-input-angle protection, and 8-pass oversized-face centroid seeding), feeds post-arrangement segments to quad-mode `seed_grid`, recovers named boundary chains topologically via Spade constrained-edge walks without `.unwrap()` (plus private `refine_longest_edge_with_splits` for Rivara `RefineZone` expansion while keeping `pub fn refine_longest_edge` unchanged), preserves exact material coordinates for arrangement vertices, and exports `junction_vertices` (internal-line crossings and T-junctions only, empty on legacy Fast Path A/B panels) on `TriangulatedContour` and `MeshedPolygon`.
- **Curved-outline grading (`src/garment/grading/apply.rs`):** `grade_polygon` maps internal-line anchors with outer-corner pinning first, then normalized arclength-fraction pinning onto flattened graded outer edges (`0.0 m` bow) and graded hole rims, falling back to `field.map` in the interior. Strictly disjoint near-boundary base anchors (`1e-12 < d <= 10 µm`) skip pinning whenever pulling them onto the boundary would create a new junction below the `2.0°` material / `1.0°` metric floor (so they grade via `field.map` as on `71da698`, while exact `0.0 m` anchors and `>= 2.0°` / `>= 1.0°` anchors remain pinned). Non-zero `line.tangents` transform consistently via scale-first `try_normalize` (avoiding underflow/NaN on subnormal-squared tangents), corner-disambiguated edge derivative frames (independent `tau_base` / `tau_graded`, near-zero derivative fallback, and de Casteljau sub-arc scaling) on boundaries, and the local 2×2 `Field` Jacobian `J_field(p)` for interior curved anchors (straight interior lines remain bit-identical).
- **DXF-AAMA importer (`src/garment/dxf_aama/template.rs`):** Clips trailing exterior samples within `FIT_BAND_M = 0.30 mm` at exact outer/hole boundary hits, forward-extends or orthogonally projects near-touching interior ends (`<= 0.15 mm`) onto outer/hole rims at zero gap, pre-filters non-intersecting `10..100 µm` parallel corridors via sorted-bucket `EdgeGrid`, and builds the arrangement/mesh once on the happy path with error-attribution and divide-and-conquer binary isolation fallback (`O(log N)` builds per unattributed bad line).
- **Remaining limitations:** `CompiledGarment::junction_vertices` OGC contact-exclusion wiring and topological `extend_straight` (Step 3), and zero-gap drafting helpers in `lines2d.rs` / `authoring/topology.rs` (Step 4) are not yet wired. On a curved edge with asymmetric flattening chord shifts larger than `EPS_SNAP_M` (`10 µm`), a `shape_from_ring` or sub-arc curve can exceed the collinear projection band and is reported honestly in `GradedPanel.problem`.

## Verification

`tests/meshing.rs` checks boundary constraints, the local Delaunay property on internal edges, metric area/angles, reproducibility, mass and seam-length conservation under refinement, and budget failures. Anisotropic cases include an axis rotated by 37°. `tests/crossing_lines.rs` checks historical fixture bit-identity against base `71da698` (49 historical templates/presets plus 3 `LegacyDisjointWithFallback` near-miss fixtures), crossing/T-junction/hole-touch manifold meshing, angle/area bounds away from acute junctions, narrow outline slit and dart-hole corner exclusion, entry-point validation parity, area/mass preservation across triangle/quad/Rivara modes, quilting lattices (including the 200-line `100 × 100` performance check), collinear/near-miss handling, hole-vs-closed-shape matrices, and curved-outline grading (including subnormal-squared tangents).

Commands and captures: [first fitting](first-fit.md). Density reduces geometric contact error but does not replace continuous collision or face contacts.

## Sources consulted

- [Spade constrained triangulation and refinement](https://docs.rs/spade/2.15.1/spade/struct.ConstrainedDelaunayTriangulation.html): API used, Steiner insertion and quality limits.
- [Refinement parameters](https://docs.rs/spade/2.15.1/spade/struct.RefinementParameters.html): area, angle, budget and exterior-face exclusion.
- [Spade repository and license](https://github.com/Stoeoef/spade/blob/master/Cargo.toml): MIT OR Apache-2.0. This backend is a declared dependency, not a claimed reimplementation.
