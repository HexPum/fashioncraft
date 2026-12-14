# Public-manual behavior ledger

This ledger summarizes, by workflow category, what was studied from public garment-authoring documentation and what FashionCraft (and ClothCraft before it) decided to implement independently. The specific external sources and URLs are kept privately by the owner. No proprietary code, tutorial assets, screenshots or interface artwork were imported into FashionCraft or ClothCraft.

## Summary by category

| Category | Workflows studied | Independent FashionCraft decisions and scope | Remaining work / limits |
|---|---|---|---|
| **2D contours & curves** | Polygon contour drafting with successive points, point cancellation, curve handle editing, straight/curved segment conversion, adding/removing points, splitting lines by length/ratio/count | Meter-based 2D board, 10 mm snap, straight and cubic Bézier contours (W3C [SVG path representation](https://www.w3.org/TR/SVG/paths.html) with de Casteljau subdivision at 0.25 mm tolerance), either winding, Delaunay compilation, numeric point editing and unsewn contour splits | Safe reference migration for sewn curves and exact curve intersection predicates |
| **Internal paths, mirrors & booleans** | Drawing internal paths with points/curves, offsetting contours/segments as internal lines, linked mirror/instance editing and unlinking | Open internal Bézier paths with editable handles, whole-path sewing in 2D/3D, eased ruffle strip helper, numeric primitives, independent mirrors, paired linked mirrors and polygon booleans/holes ([drafting-tools.md](drafting-tools.md)) | General offsets, joined/crossing internal paths and same-panel symmetry |
| **Sewing** | 2D and 3D segment sewing, free/partial sewing with matching-length guides, 1:N and M:N ordered multi-edge sewing, direction and length-difference inspection | Named full and partial boundary ranges, ordered 1:N/M:N chains, endpoint labels/ticks, sparse colored correspondence links, length delta, explicit reversal/easing and implicit penalty seams | Manufacturing seam semantics and dedicated workshop notch editing |
| **Arrangement & folds** | Translating/rotating panels with a 3D gizmo while simulation is off, body-volume arrangement points with wrap preview, fold arrangement around an internal line | World-axis gizmos, numeric placement, release-to-commit, Escape-to-cancel, named body arrangement anchors and preflight clearance diagnostics | Local fold arrangement preview independent of rest geometry and curved wraps with intersection checks |
| **Simulation controls & pins** | Point/region pins attached to world or avatar, separating Freeze (held pose that still collides) from Deactivate (excluded from simulation/contact) | Static template pins, transient barycentric grabbing and explicit state-separation contract ([essential-authoring-tools.md](essential-authoring-tools.md)) | Full persistent pin editor, region selection remesh rules and complete Freeze/Deactivate lifecycle |
| **Workspace & 3D display** | Side-by-side 3D and 2D workspaces, grouped contextual toolbars, object/properties panels and viewport-local 3D display controls (grid, ground shadow, surface visibility) | Compact grouped tool rail, resizable/focusable 3D and 2D panes, real piece browser, contextual Piece/Fabric/Simulation tabs, gear dropdown for viewport display and original vector icons ([workspace-ui.md](workspace-ui.md)) | No product parity or GPU acceptance implied by UI resemblance |
| **Interchange & open patterns** | Separating Standard/AAMA/ASTM DXF, vector PDF/SVG, glTF/GLB, OBJ, FBX, Alembic, USD/USDZ, point caches and material sets; inspecting FreeSewing's Teagan/Titan/Jett export guides | Direction-specific import/export contracts ([interoperability.md](interoperability.md)) and web links to FreeSewing designs ([pattern-library investigation](drafting-tools.md#web-pattern-library-investigation)); native third-party project formats are not supported | Format capability notes are not binary specifications; consult normative format specs before coding |

Implementation choices come from FashionCraft's own data and solver contracts: metres in rest coordinates, immutable compiled topology, named edges, whole-document validation, generation invalidation and template history. Similar workflow intent does not imply identical implementation, full feature parity or formal clean-room certification.

## Dated study passes

### Feature-map reconciliation (2026-10-23)

The [native feature map](feature-map.md) reconciles FireflyTheReal's PR #5 (`74cd0157de5aa51e90172f59fd79dc01e05b25f5`) with `main` at `e569ac1` and the canonical EXO task catalog. It corrects historical missing-feature claims for saved simulation state, periodic recovery, linked mirrors, pane resizing and the board ruler. Pending PRs remain separate from merged capabilities. Category headings from a public manual index helped organize the inventory; PR #5's reported external feature-page readings could not be independently re-fetched and remain attributed to that proposal.

### Essential-tool & viewport passes (2026-10-15)

- The [essential-authoring-tool report](essential-authoring-tools.md) records the code audit, prioritized minimum toolkit and concrete acceptance cases. It extends the older backlog with organization/visibility, explicit simulation states, measurement/grain editing and Cut / Cut & Sew, while separating 3D authoring from manufacturing gates. Tool priorities are our engineering judgment, not a ranking supplied by external manuals.
- Internal drafting follow-up: open internal Bézier paths, editable handles, whole-path sewing, eased ruffle strips, numeric primitives, independent mirrors and polygon booleans/holes were added; [drafting-tools.md](drafting-tools.md) supersedes older status notes.
- Viewport controls follow-up: dedicated 3D viewport display controls (grid, ground shadow, surface visibility) were implemented independently behind a gear dropdown with two resizable canvases and original vector icons ([workspace-ui.md](workspace-ui.md)).

### Authoring backlog review (2026-10-14)

This pass mapped eight workflow categories from public garment-authoring manuals to ClothCraft's own storage, solver and test contracts. Descriptions are brief behavioral paraphrases; existing lower-level support was called out separately from missing UI tools at that date.

| Category | Behavior observed | Status at 2026-10-14 | Independent next slice / edge case |
|---|---|---|---|
| Point insertion & line splitting | Insert a point by clicking or specifying a length, ratio or equal subdivision count | Existing anchors move; contour point insertion/removal and measured splits absent | `DRAW-02`: split material arclength and migrate named boundary references transactionally; account for sewn curves and zero-length pieces |
| Partial / free sewing (2D) | Choose seam endpoints freely, inspect direction and length differences, use a matching-length guide | UI joins whole named edges; compiler already supports trimmed boundary ranges | `SEW-01`: editable partial ranges shared by 2D/3D, numeric metric lengths and explicit easing; reject zero/overlapping invalid ranges without losing the draft |
| Linked mirror / instance editing | Mirror/instance copies share edits; relations can be applied or removed | Duplication exists; linked editing/symmetry absent | `DRAW-03`: explicit relation graph and unlink transaction; preserve orientation and avoid recursive updates |
| Internal line offsets | Offset a contour or segment by chosen distances, optionally repeatedly or toward either side | No internal-line model, offset tool or holes | `DRAW-04`: distinguish guides, cuts and structural lines; test concave/self-crossing offsets rather than silently repairing them |
| 1:N and M:N sewing chains | Compose ordered seam sides across multiple pieces, check lengths/direction and cancel the last or entire draft | No chain editor or chain-level sewing entity; pairwise compiler has explicit notch correspondence | `SEW-02`: ordered semantic ranges plus cumulative material arclength; test discontinuities, reversal, easing and partial cancellation |
| Body arrangement points & wrap flip | Body-volume anchors offer placement previews and wrapping; gizmos refine placement | Only manual flat arrangement and numeric/gizmo transforms exist | `ARR-01`: independent anchor frames and clearance diagnostics for the supported avatar; flat placement first, curved wraps only after intersection checks exist |
| Persistent pins | Create/remove point or region pins in either view; optionally attach to the avatar | Static template pins and transient barycentric grabbing exist; no complete persistent pin editor | `SIM-01`: persist material locations, expose attachment semantics and separate world/avatar targets; define remesh behavior before adding region selection |
| Fold arrangement | Arrange a fold about an internal line before simulation, with a rotation control | Whole-panel rotation exists; local fold arrangement absent | `ARR-02`: piecewise placement with preview/undo, independent from rest geometry or a constitutive crease; reject invalid initial contact |

The [concrete backlog](../ROADMAP.md#3-concrete-authoring-backlog-from-the-manual-study) maps these categories to priorities, prerequisites and observable completion criteria. Save/recovery and realtime quality gates are FashionCraft project needs, not behaviors inferred from external documentation. No external documentation establishes any proprietary solver's internal algorithm.

## Study queue (historical)

- Internal lines, holes, precise dimensions and symmetry.
- Free sewing, 1:N / M:N sewing, notch and seam property tools.
- Arrangement points, bounding volumes and body-aware placement.
- Fabric editing, simulation controls and failure diagnostics.
- Import/export entities, options and fidelity checks, mapped to [our format requirements](../ROADMAP.md#interoperability).

For each new workflow area, describe the intended behavior by function, write an independent specification with edge cases and status, and keep any external source citations private with the owner. Do not copy manual pages or treat undocumented internals as known.
