//! Structural seam ownership validation (Rules 1–4) and redundant-cycle detection.
//!
//! Shared identically by `GarmentTemplate::compile` and `seam::audit::report` over the
//! full authored parameter span `[0, 1]` of every seam whose `BoundaryCurve`s build cleanly.

use super::{
    BoundaryCurve, BoundaryRef, MAX_CUTS_PER_EDGE, MAX_LAYERS_PER_POINT,
    exclusions::{
        ActiveSeamCurve, EPS, build_1d_components, co_refine_1d, component_has_shifted_self_cycle,
        component_is_non_sliver, extract_cycle_seam_sets, extract_edge_links,
        find_overlapping_edges, format_cut_overflow_error, non_sliver_qualifying_subs,
    },
    interpolate,
};
use std::collections::{BTreeMap, BTreeSet};

/// Canonical authored boundary identifier matching `audit::report`: `(panel_id, "edge:<name>" | "side:<Side>")`.
pub(crate) type BoundaryKey = (String, String);

pub(crate) fn boundary_key(r: &BoundaryRef) -> BoundaryKey {
    (
        r.panel.clone(),
        r.edge
            .as_ref()
            .map_or_else(|| format!("side:{:?}", r.side), |e| format!("edge:{e}")),
    )
}

pub(crate) fn format_redundant_cycle_warning(ids: &[String]) -> String {
    format!(
        "Redundant seam cycle ({}) adds stiffness; star topology is recommended",
        ids.join(", ")
    )
}

/// Authored and compiled boundary information for one seam passed into `validate_ownership`.
pub(crate) struct OwnershipSeam<'a> {
    pub seam_idx: usize,
    pub id: &'a str,
    /// Every `BoundaryRef` on this seam whose curve built cleanly: `(BoundaryKey, range)`.
    pub valid_refs: &'a [(BoundaryKey, [f64; 2])],
    /// Per-leaf boundary keys in traversal order of `a.leaves()`.
    pub a_keys: &'a [BoundaryKey],
    /// Per-leaf boundary keys in traversal order of `b.leaves()` (already reversed when `reverse_b`).
    pub b_keys: &'a [BoundaryKey],
    /// Present iff both side A and side B concatenated into valid `BoundaryCurve`s.
    pub curves: Option<(&'a BoundaryCurve, &'a BoundaryCurve)>,
    /// Authored interior correspondence knots (falls back to linear if malformed).
    pub notches: &'a [[f64; 2]],
    /// Runtime zipper closure upper bound in side-A normalized parameter space `[0, 1]`
    /// (`1.0` when no zipper is attached).
    pub until: f64,
    /// Runtime torn stretches in side-A normalized parameter space (empty when none).
    pub torn: &'a [[f64; 2]],
}

/// Result of structural seam ownership validation over `[0, 1]` of all seams (plus runtime
/// zipper/tear cut-budget validation).
#[derive(Clone, Debug, Default)]
pub(crate) struct OwnershipReport {
    /// Unique `(seam_index, BoundaryKey)` pairs violating Rules 1–4.
    /// Invariant: `compile_error.is_some() == !boundary_conflicts.is_empty()`.
    pub boundary_conflicts: BTreeSet<(usize, BoundaryKey)>,
    /// Subset of `boundary_conflicts` caused by exceeding `MAX_CUTS_PER_EDGE`.
    pub cut_overflow_conflicts: BTreeSet<(usize, BoundaryKey)>,
    /// Clear refusal message when any structural or runtime co-refinement component exceeds
    /// `MAX_CUTS_PER_EDGE`, naming the participating seams.
    pub cut_overflow_error: Option<String>,
    /// First fatal error message for `GarmentTemplate::compile()`.
    pub compile_error: Option<String>,
    /// Deduplicated canonical sorted seam-ID lists for redundant unshifted seam cycles.
    pub redundant_cycles: BTreeSet<Vec<String>>,
}

impl OwnershipReport {
    fn record_conflict(&mut self, seam_idx: usize, key: BoundaryKey, err: impl FnOnce() -> String) {
        self.boundary_conflicts.insert((seam_idx, key));
        if self.compile_error.is_none() {
            self.compile_error = Some(err());
        }
    }

    fn record_cut_overflow(&mut self, seam_idx: usize, key: BoundaryKey, err: &str) {
        self.cut_overflow_conflicts.insert((seam_idx, key.clone()));
        if self.cut_overflow_error.is_none() {
            self.cut_overflow_error = Some(err.to_string());
        }
        self.record_conflict(seam_idx, key, || err.to_string());
    }
}

fn sanitized_knots(notches: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut knots = Vec::with_capacity(notches.len() + 2);
    let mut prev = [0.0, 0.0];
    knots.push(prev);
    for &knot in notches {
        if (0..2)
            .any(|i| !knot[i].is_finite() || knot[i] <= prev[i] + 1e-9 || knot[i] >= 1.0 - 1e-9)
        {
            return vec![[0.0, 0.0], [1.0, 1.0]];
        }
        knots.push(knot);
        prev = knot;
    }
    knots.push([1.0, 1.0]);
    knots
}

fn leaf_subrange(curve: &BoundaryCurve, u0: f64, u1: f64, um: f64) -> Option<(usize, [f64; 2])> {
    let dist_m = um.clamp(0.0, 1.0) * curve.length;
    let mut chosen = None;
    let mut last = None;
    let mut leaf_count = 0usize;
    for leaf in curve.leaves() {
        leaf_count += 1;
        if chosen.is_none() && dist_m < leaf.offset + leaf.length {
            chosen = Some(leaf);
        }
        last = Some(leaf);
    }
    let leaf = chosen.or(last)?;
    if leaf.length <= 0.0 {
        return None;
    }
    let is_first = leaf.leaf_idx == 0;
    let is_last = leaf.leaf_idx + 1 == leaf_count;
    let leaf_s = |u: f64| -> f64 {
        let tau = if is_first && u <= 0.0 {
            0.0
        } else if is_last && u >= 1.0 {
            1.0
        } else {
            ((u.clamp(0.0, 1.0) * curve.length - leaf.offset) / leaf.length).clamp(0.0, 1.0)
        };
        let t = if leaf.reverse { 1.0 - tau } else { tau };
        if t <= 0.0 {
            leaf.range[0]
        } else if t >= 1.0 {
            leaf.range[1]
        } else {
            (leaf.range[0] + t * (leaf.range[1] - leaf.range[0]))
                .clamp(leaf.range[0], leaf.range[1])
        }
    };
    let r0 = leaf_s(u0);
    let r1 = leaf_s(u1);
    Some((leaf.leaf_idx, [r0.min(r1), r0.max(r1)]))
}

/// Distinct-seam overlap sweep in `O(M log M)` over `(lo, hi, seam_pos, tag)` intervals.
/// Tracks the furthest two endpoints owned by distinct seams so every interval overlapping
/// any earlier interval from a different seam is flagged without quadratic pair enumeration.
fn sweep_distinct_seam_overlaps<T: Copy>(
    mut spans: Vec<(f64, f64, usize, T)>,
    eps: f64,
    mut on_conflict: impl FnMut(usize, T),
) {
    if spans.len() < 2 {
        return;
    }
    spans.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    // Invariant: `furthest_1` has the maximum `hi` seen so far; if `furthest_2` is `Some`,
    // it has the maximum `hi` among all prior intervals whose seam differs from `furthest_1.1`.
    let mut furthest_1: Option<(f64, usize, T)> = None;
    let mut furthest_2: Option<(f64, usize, T)> = None;
    for (lo, hi, seam_pos, tag) in spans {
        if let Some((end1, owner1, tag1)) = furthest_1 {
            if owner1 != seam_pos {
                if lo < end1.min(hi) - eps {
                    on_conflict(seam_pos, tag);
                    on_conflict(owner1, tag1);
                }
            } else if let Some((end2, owner2, tag2)) = furthest_2
                && lo < end2.min(hi) - eps
            {
                on_conflict(seam_pos, tag);
                on_conflict(owner2, tag2);
            }
        }
        match furthest_1 {
            None => furthest_1 = Some((hi, seam_pos, tag)),
            Some((end1, owner1, _)) if owner1 == seam_pos => {
                if hi > end1 {
                    furthest_1 = Some((hi, seam_pos, tag));
                }
            }
            Some((end1, owner1, tag1)) => {
                if hi > end1 {
                    furthest_2 = Some((end1, owner1, tag1));
                    furthest_1 = Some((hi, seam_pos, tag));
                } else if furthest_2.is_none_or(|(end2, _, _)| hi > end2) {
                    furthest_2 = Some((hi, seam_pos, tag));
                }
            }
        }
    }
}

/// Distinct-seam overlap sweep over `(lo, hi, eps, seam_pos, tag)` intervals where each span
/// carries its own mapped boundary-parameter tolerance `eps`. Uses a Pareto frontier sorted by
/// ascending `eps` so an unrelated coarser-tolerance span never masks a finer-tolerance overlap;
/// when all spans share one `eps`, the frontier has size 1.
fn sweep_distinct_seam_overlaps_per_span<T: Copy>(
    mut spans: Vec<(f64, f64, f64, usize, T)>,
    mut on_conflict: impl FnMut(usize, T),
) {
    if spans.len() < 2 {
        return;
    }
    spans.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.3.cmp(&b.3))
    });
    type Best<T> = (f64, usize, T);
    let mut frontier: Vec<(f64, Best<T>, Option<Best<T>>)> = Vec::new();
    for (lo, hi, eps, seam_pos, tag) in spans {
        if hi - lo <= eps {
            continue;
        }
        frontier.retain_mut(|(_, b1, b2)| {
            if b2.is_some_and(|(end2, _, _)| end2 <= lo) {
                *b2 = None;
            }
            b1.0 > lo
        });
        for &(prev_eps, (end1, owner1, tag1), best2) in &frontier {
            let tol = prev_eps.max(eps);
            if owner1 != seam_pos {
                if lo < end1.min(hi) - tol {
                    on_conflict(seam_pos, tag);
                    on_conflict(owner1, tag1);
                }
            } else if let Some((end2, owner2, tag2)) = best2
                && lo < end2.min(hi) - tol
            {
                on_conflict(seam_pos, tag);
                on_conflict(owner2, tag2);
            }
        }
        let dominated = frontier.iter().any(|&(prev_eps, (end1, _, _), best2)| {
            prev_eps <= eps && end1 >= hi && best2.is_some_and(|(end2, _, _)| end2 >= hi)
        });
        if dominated {
            continue;
        }
        match frontier.binary_search_by(|(prev_eps, _, _)| prev_eps.total_cmp(&eps)) {
            Ok(idx) => {
                let (_, b1, b2) = &mut frontier[idx];
                if b1.1 == seam_pos {
                    if hi > b1.0 {
                        *b1 = (hi, seam_pos, tag);
                    }
                } else if hi > b1.0 {
                    *b2 = Some(*b1);
                    *b1 = (hi, seam_pos, tag);
                } else if b2.is_none_or(|(end2, _, _)| hi > end2) {
                    *b2 = Some((hi, seam_pos, tag));
                }
            }
            Err(idx) => {
                frontier.insert(idx, (eps, (hi, seam_pos, tag), None));
            }
        }
        let mut best_both_hi = f64::NEG_INFINITY;
        frontier.retain(|&(_, (end1, _, _), best2)| {
            if end1 <= best_both_hi {
                return false;
            }
            if let Some((end2, _, _)) = best2 {
                best_both_hi = best_both_hi.max(end1.min(end2));
            }
            true
        });
    }
}

fn seam_leaf_key<'a>(
    seam: &'a OwnershipSeam<'_>,
    leaf_idx: usize,
    is_b: bool,
) -> Option<&'a BoundaryKey> {
    if is_b {
        seam.b_keys.get(leaf_idx)
    } else {
        seam.a_keys.get(leaf_idx)
    }
}

/// Validates Rules 1–4 over `[0, 1]` of all seams whose curves build cleanly and collects
/// deduplicated static redundant unshifted seam cycles.
pub(crate) fn validate_ownership(seams: &[OwnershipSeam<'_>]) -> OwnershipReport {
    let mut report = OwnershipReport::default();

    // Rule 1 (Part A): authored intra-seam self-overlap on identical BoundaryKey.
    for seam in seams {
        let mut by_key: BTreeMap<&BoundaryKey, Vec<[f64; 2]>> = BTreeMap::new();
        for (key, range) in seam.valid_refs {
            if range[0].is_finite() && range[1].is_finite() && range[1] > range[0] {
                by_key.entry(key).or_default().push(*range);
            }
        }
        for (key, mut spans) in by_key {
            if spans.len() < 2 {
                continue;
            }
            spans.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
            let mut furthest = spans[0][1];
            for span in &spans[1..] {
                if span[0] < furthest.min(span[1]) - EPS {
                    let key_owned = key.clone();
                    report.record_conflict(seam.seam_idx, key_owned, || {
                        format!("Overlapping seam ownership on {} / {}", key.0, key.1)
                    });
                    break;
                }
                furthest = furthest.max(span[1]);
            }
        }
    }

    // Rule 2 (Level 1): corresponding leaf-pair stretches (NOT Cartesian product).
    // For any two distinct seams pairing the exact same unordered boundary pair P = {K_a, K_b},
    // their corresponding stretches must not overlap on either K_a or K_b.
    let mut knots_per_seam: Vec<Vec<[f64; 2]>> = Vec::with_capacity(seams.len());
    type PairBucketKey<'a> = (&'a BoundaryKey, &'a BoundaryKey, &'a BoundaryKey);
    let mut pair_map: BTreeMap<PairBucketKey<'_>, Vec<(f64, f64, usize, ())>> = BTreeMap::new();

    for (pos, seam) in seams.iter().enumerate() {
        let knots = sanitized_knots(seam.notches);
        if let Some((a_curve, b_curve)) = seam.curves {
            let mut partition = vec![0.0, 1.0];
            partition.extend(a_curve.joints());
            partition.extend(
                b_curve
                    .joints()
                    .into_iter()
                    .map(|t| interpolate(&knots, t, 1)),
            );
            partition.extend(knots.iter().map(|k| k[0]));
            partition.sort_by(f64::total_cmp);
            partition.dedup_by(|x, y| (*x - *y).abs() < EPS);

            for interval in partition.windows(2) {
                let [s0, s1] = [interval[0], interval[1]];
                if s1 - s0 <= EPS {
                    continue;
                }
                let sm = 0.5 * (s0 + s1);
                let t0 = interpolate(&knots, s0, 0);
                let t1 = interpolate(&knots, s1, 0);
                let tm = interpolate(&knots, sm, 0);
                let (Some((leaf_a, r_a)), Some((leaf_b, r_b))) = (
                    leaf_subrange(a_curve, s0, s1, sm),
                    leaf_subrange(b_curve, t0, t1, tm),
                ) else {
                    continue;
                };
                let (Some(k_a), Some(k_b)) = (seam.a_keys.get(leaf_a), seam.b_keys.get(leaf_b))
                else {
                    continue;
                };
                let (p0, p1) = if k_a <= k_b { (k_a, k_b) } else { (k_b, k_a) };
                pair_map
                    .entry((p0, p1, k_a))
                    .or_default()
                    .push((r_a[0], r_a[1], pos, ()));
                pair_map
                    .entry((p0, p1, k_b))
                    .or_default()
                    .push((r_b[0], r_b[1], pos, ()));
            }
        }
        knots_per_seam.push(knots);
    }

    for ((_, _, k_side), spans) in pair_map {
        sweep_distinct_seam_overlaps(spans, EPS, |seam_pos, ()| {
            let seam_idx = seams[seam_pos].seam_idx;
            report.record_conflict(seam_idx, k_side.clone(), || {
                format!("Overlapping seam ownership on {} / {}", k_side.0, k_side.1)
            });
        });
    }

    // Rule 3 (fast local per-boundary pre-filter): reject > MAX_LAYERS_PER_POINT distinct seams
    // overlapping at any point on one BoundaryKey in O(M log M) before 1D co-refinement.
    let mut refs_by_boundary: BTreeMap<&BoundaryKey, Vec<(usize, [f64; 2])>> = BTreeMap::new();
    for (pos, seam) in seams.iter().enumerate() {
        for (key, range) in seam.valid_refs {
            if range[0].is_finite() && range[1].is_finite() && range[1] - range[0] > EPS {
                refs_by_boundary.entry(key).or_default().push((pos, *range));
            }
        }
    }

    let mut locally_capped_positions: BTreeSet<usize> = BTreeSet::new();
    for (key, mut entries) in refs_by_boundary {
        if entries.len() <= MAX_LAYERS_PER_POINT {
            continue;
        }
        // Merge overlapping intervals within each individual seam so one seam counts at most +1.
        entries.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1[0].total_cmp(&b.1[0]))
                .then_with(|| a.1[1].total_cmp(&b.1[1]))
        });
        let mut merged: Vec<(usize, [f64; 2])> = Vec::with_capacity(entries.len());
        for (pos, range) in entries {
            if let Some(last) = merged.last_mut()
                && last.0 == pos
                && range[0] <= last.1[1] + EPS
            {
                last.1[1] = last.1[1].max(range[1]);
                continue;
            }
            merged.push((pos, range));
        }

        let mut xs: Vec<f64> = Vec::with_capacity(merged.len() * 2);
        for &(_, [lo, hi]) in &merged {
            xs.push(lo);
            xs.push(hi);
        }
        xs.sort_by(f64::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() <= EPS);
        if xs.len() < 2 {
            continue;
        }

        let mut diff = vec![0isize; xs.len()];
        for &(_, [lo, hi]) in &merged {
            let a = xs.partition_point(|&x| x + EPS < lo);
            let b = xs.partition_point(|&x| x + EPS < hi);
            if a < b && b < diff.len() {
                diff[a] += 1;
                diff[b] -= 1;
            }
        }

        let mut over_cap: Vec<[f64; 2]> = Vec::new();
        let mut active = 0isize;
        for k in 0..xs.len() - 1 {
            active += diff[k];
            if active as usize > MAX_LAYERS_PER_POINT && xs[k + 1] - xs[k] > EPS {
                if let Some(last) = over_cap.last_mut()
                    && (xs[k] - last[1]).abs() <= EPS
                {
                    last[1] = xs[k + 1];
                } else {
                    over_cap.push([xs[k], xs[k + 1]]);
                }
            }
        }
        if over_cap.is_empty() {
            continue;
        }

        let mut hit_positions: Vec<usize> = Vec::new();
        for &(pos, [lo, hi]) in &merged {
            let idx = over_cap.partition_point(|o| o[1] <= lo + EPS);
            if over_cap.get(idx).is_some_and(|o| o[0] < hi - EPS) {
                locally_capped_positions.insert(pos);
                hit_positions.push(pos);
            }
        }
        if !hit_positions.is_empty() {
            let mut offending_ids: Vec<&str> = hit_positions.iter().map(|&p| seams[p].id).collect();
            offending_ids.sort_unstable();
            offending_ids.dedup();
            let seam_list = offending_ids.join(", ");
            for pos in hit_positions {
                let seam_idx = seams[pos].seam_idx;
                report.record_conflict(seam_idx, key.clone(), || {
                    format!(
                        "More than {MAX_LAYERS_PER_POINT} layers overlap on {} / {} (seams: {seam_list})",
                        key.0, key.1
                    )
                });
            }
        }
    }

    // Step 4: Compiled canonical mesh-edge checks (Rule 1 Part B, Rule 2 Level 2,
    // Rule 3 global 1D transitive layer cap, Rule 4 shifted self-cycles & MAX_CUTS_PER_EDGE,
    // and static authored redundant-cycle warnings) over [0, 1] of all seams with valid curves
    // not already rejected by the local stack cap.
    let mut active_curves: Vec<ActiveSeamCurve<'_>> = Vec::new();
    for (pos, seam) in seams.iter().enumerate() {
        if locally_capped_positions.contains(&pos) {
            continue;
        }
        let Some((a, b)) = seam.curves else {
            continue;
        };
        active_curves.push(ActiveSeamCurve {
            seam_idx: pos,
            seam_id: seam.id,
            a,
            b,
            a_keys: seam.a_keys,
            b_keys: seam.b_keys,
            a_is_internal_line: &[],
            b_is_internal_line: &[],
            knots: &knots_per_seam[pos],
            until: 1.0,
            torn: &[],
        });
    }
    if active_curves.is_empty() {
        return report;
    }

    let extracted = extract_edge_links(&active_curves);
    let links = extracted.links;
    let eps_alpha = extracted.eps_alpha;
    let snap_alpha = extracted.snap_alpha;
    let edge_len_m = extracted.edge_len_m;
    let edge_canon_key = extracted.edge_canon_key;
    let overlapping_edges = find_overlapping_edges(&links);
    if overlapping_edges.is_empty() {
        return report;
    }

    // Rule 1 (Part B): compiled intra-seam collinear self-overlap on the same canonical mesh edge.
    type CanonicalEdge = (usize, usize);
    type SeamEdgeSpan = (f64, f64, f64, usize, bool);
    let mut by_seam_edge: BTreeMap<(usize, CanonicalEdge), Vec<SeamEdgeSpan>> = BTreeMap::new();
    for link in &links {
        let [a0, a1] = link.alpha_a;
        by_seam_edge
            .entry((link.seam_idx, link.e_a))
            .or_default()
            .push((
                a0.min(a1),
                a0.max(a1),
                link.overlap_eps_a,
                link.leaf_a,
                false,
            ));
        let [b0, b1] = link.alpha_b;
        by_seam_edge
            .entry((link.seam_idx, link.e_b))
            .or_default()
            .push((
                b0.min(b1),
                b0.max(b1),
                link.overlap_eps_b,
                link.leaf_b,
                true,
            ));
    }
    for ((pos, _edge), mut spans) in by_seam_edge {
        if spans.len() < 2 {
            continue;
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        let mut frontier: Vec<(f64, f64, usize, bool)> = Vec::new();
        for &(lo, hi, eps, leaf_idx, is_b) in &spans {
            if hi - lo <= eps {
                continue;
            }
            frontier.retain(|&(_, prev_hi, _, _)| prev_hi > lo);
            for &(prev_eps, prev_hi, prev_leaf, prev_is_b) in &frontier {
                if lo < prev_hi.min(hi) - prev_eps.max(eps) {
                    let seam = &seams[pos];
                    if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                        report.record_conflict(seam.seam_idx, key.clone(), || {
                            format!("Overlapping seam ownership on {} / {}", key.0, key.1)
                        });
                    }
                    if let Some(key) = seam_leaf_key(seam, prev_leaf, prev_is_b) {
                        report.record_conflict(seam.seam_idx, key.clone(), || {
                            format!("Overlapping seam ownership on {} / {}", key.0, key.1)
                        });
                    }
                }
            }
            let dominated = frontier
                .iter()
                .any(|&(prev_eps, prev_hi, _, _)| prev_eps <= eps && prev_hi >= hi);
            if !dominated {
                frontier.retain(|&(prev_eps, prev_hi, _, _)| !(prev_eps >= eps && prev_hi <= hi));
                let insert_at = frontier.partition_point(|&(prev_eps, _, _, _)| prev_eps < eps);
                frontier.insert(insert_at, (eps, hi, leaf_idx, is_b));
            }
        }
    }

    // Rule 2 (Level 2): cross-seam canonical mesh-edge pair overlap on either side
    // (covers collinear internal lines P.L1 <-> Q.edge and P.L2 <-> Q.edge).
    //
    // We check BOTH:
    // 1. `(ep0, ep1, side_edge)`: catches collinear aliases on BOTH sides (`P.L1 <-> Q.M1` and
    //    `P.L2 <-> Q.M2`) linking the same canonical mesh edge pair.
    // 2. `(side_edge, other_boundary_key)`: catches a collinear alias on ONE side (`P.L1` and
    //    `P.L2` sharing canonical mesh edge `e_P`) sewn to the SAME partner `BoundaryKey`
    //    (`Q.edge`) even when the spans on `Q.edge` occupy disjoint mesh edges (making Level 2
    //    match Level 1's "either side" semantics independently of `Q.edge`'s mesh resolution).
    type EdgePairKey = (CanonicalEdge, CanonicalEdge, CanonicalEdge);
    type EdgePairSpan = (f64, f64, f64, usize, (usize, bool));
    let mut edge_pair_map: BTreeMap<EdgePairKey, Vec<EdgePairSpan>> = BTreeMap::new();
    let mut edge_partner_key_map: BTreeMap<(CanonicalEdge, &BoundaryKey), Vec<EdgePairSpan>> =
        BTreeMap::new();
    for link in &links {
        let (ep0, ep1) = if link.e_a <= link.e_b {
            (link.e_a, link.e_b)
        } else {
            (link.e_b, link.e_a)
        };
        let [a0, a1] = link.alpha_a;
        let span_a = (
            a0.min(a1),
            a0.max(a1),
            link.overlap_eps_a,
            link.seam_idx,
            (link.leaf_a, false),
        );
        edge_pair_map
            .entry((ep0, ep1, link.e_a))
            .or_default()
            .push(span_a);
        let [b0, b1] = link.alpha_b;
        let span_b = (
            b0.min(b1),
            b0.max(b1),
            link.overlap_eps_b,
            link.seam_idx,
            (link.leaf_b, true),
        );
        edge_pair_map
            .entry((ep0, ep1, link.e_b))
            .or_default()
            .push(span_b);

        let seam = &seams[link.seam_idx];
        if let Some(k_b) = seam_leaf_key(seam, link.leaf_b, true) {
            edge_partner_key_map
                .entry((link.e_a, k_b))
                .or_default()
                .push(span_a);
        }
        if let Some(k_a) = seam_leaf_key(seam, link.leaf_a, false) {
            edge_partner_key_map
                .entry((link.e_b, k_a))
                .or_default()
                .push(span_b);
        }
    }
    for ((_, _, _side_edge), spans) in edge_pair_map {
        sweep_distinct_seam_overlaps_per_span(spans, |pos, (leaf_idx, is_b)| {
            let seam = &seams[pos];
            if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                report.record_conflict(seam.seam_idx, key.clone(), || {
                    format!("Overlapping seam ownership on {} / {}", key.0, key.1)
                });
            }
        });
    }
    for ((_side_edge, _partner_key), spans) in edge_partner_key_map {
        sweep_distinct_seam_overlaps_per_span(spans, |pos, (leaf_idx, is_b)| {
            let seam = &seams[pos];
            if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                report.record_conflict(seam.seam_idx, key.clone(), || {
                    format!("Overlapping seam ownership on {} / {}", key.0, key.1)
                });
            }
        });
    }

    // Rule 3 (global 1D transitive layer cap) & Rule 4 (shifted self-cycles and MAX_CUTS_PER_EDGE).
    let corefined = co_refine_1d(
        &links,
        &eps_alpha,
        &snap_alpha,
        &edge_len_m,
        &edge_canon_key,
        &overlapping_edges,
        MAX_CUTS_PER_EDGE,
    );
    if !corefined.overflow_participants.is_empty() {
        let offending: Vec<&str> = corefined
            .overflow_participants
            .iter()
            .map(|&(pos, _, _)| seams[pos].id)
            .collect();
        let err_msg = format_cut_overflow_error(&offending);
        for &(pos, leaf_idx, is_b) in &corefined.overflow_participants {
            let seam = &seams[pos];
            if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                report.record_cut_overflow(seam.seam_idx, key.clone(), &err_msg);
            }
        }
    }

    let components = build_1d_components(&links, &eps_alpha, &edge_canon_key, &corefined, false);
    let non_sliver_over_cap = non_sliver_qualifying_subs(
        &components,
        |comp| {
            let distinct_layers: BTreeSet<(usize, usize)> =
                comp.sub_edges.iter().copied().collect();
            distinct_layers.len() > MAX_LAYERS_PER_POINT
        },
        &corefined.cuts,
        &eps_alpha,
        &edge_len_m,
        &edge_canon_key,
    );
    let seam_ids: Vec<&str> = seams.iter().map(|s| s.id).collect();
    let mut over_cap_participants: Vec<(usize, usize, bool)> = Vec::new();
    for comp in &components {
        // Rule 4: shifted self-cycle (exact physical round-trip displacement > 10 µm on a
        // component with >= 3 sub-intervals, preserving legitimate 2-node single-seam self-folds
        // across disjoint halves of one mesh edge).
        if component_has_shifted_self_cycle(comp, &links, &eps_alpha, &snap_alpha, &edge_len_m) {
            for &(pos, leaf_idx, is_b) in &comp.participants {
                let seam = &seams[pos];
                if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                    report.record_conflict(seam.seam_idx, key.clone(), || {
                        "Transitive seam cycle shifts a boundary onto itself".into()
                    });
                }
            }
            continue;
        }

        // Rule 3: global per-point transitive layer cap.
        // Count distinct canonical mesh edges (so <= 10 µm rounding duplicates of the same edge
        // do not inflate the layer count) and measure each contiguous `> MAX_LAYERS_PER_POINT`
        // stretch whole (merged across notches, zippers, tears, abutting sub-seams, and shared
        // mesh vertices) before applying the `<= 10 µm` sliver exemption.
        let distinct_layers: BTreeSet<(usize, usize)> = comp.sub_edges.iter().copied().collect();
        if distinct_layers.len() > MAX_LAYERS_PER_POINT
            && comp
                .sub_edges
                .iter()
                .zip(&comp.sub_cut_indices)
                .any(|(&e, &j)| non_sliver_over_cap.contains(&(e, j)))
        {
            over_cap_participants.extend_from_slice(&comp.participants);
            continue;
        }

        // Valid component: detect static redundant unshifted seam cycles for audit warnings.
        // Apply the same non-sliver filter as Rule 3 so <= 10 µm transition-point overlaps
        // (e.g. alternating zipper switch points) do not emit spurious redundant-cycle warnings.
        let is_non_sliver = component_is_non_sliver(comp, &eps_alpha, &edge_len_m);
        if is_non_sliver && distinct_layers.len() >= 3 {
            for cycle in extract_cycle_seam_sets(comp, &seam_ids) {
                report.redundant_cycles.insert(cycle);
            }
        }
    }
    if !over_cap_participants.is_empty() {
        let mut offending_ids: Vec<&str> = over_cap_participants
            .iter()
            .map(|&(pos, _, _)| seams[pos].id)
            .collect();
        offending_ids.sort_unstable();
        offending_ids.dedup();
        let seam_list = offending_ids.join(", ");
        for (pos, leaf_idx, is_b) in over_cap_participants {
            let seam = &seams[pos];
            if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                report.record_conflict(seam.seam_idx, key.clone(), || {
                    format!(
                        "More than {MAX_LAYERS_PER_POINT} layers are transitively sewn together along a shared seam stretch (seams: {seam_list})"
                    )
                });
            }
        }
    }

    // Runtime cut-budget parity check: when any unconflicted seam has a partial zipper
    // (`0 < until < 1`) or tears (`!torn.is_empty()`), verify that runtime breakpoints do not
    // push 1D co-refinement past `MAX_CUTS_PER_EDGE`, preventing silent fallback in
    // `compute_exclusions_and_welding`. Isolate seams that already recorded a boundary conflict
    // so an unrelated invalid seam never masks or contaminates independent cut-overflow reports.
    let conflicted_seam_indices: BTreeSet<usize> = report
        .boundary_conflicts
        .iter()
        .map(|&(idx, _)| idx)
        .collect();
    if seams.iter().enumerate().any(|(pos, s)| {
        !locally_capped_positions.contains(&pos)
            && !conflicted_seam_indices.contains(&s.seam_idx)
            && ((s.until.is_finite() && s.until < 1.0) || !s.torn.is_empty())
    }) {
        let mut runtime_curves: Vec<ActiveSeamCurve<'_>> = Vec::new();
        for (pos, seam) in seams.iter().enumerate() {
            if locally_capped_positions.contains(&pos)
                || conflicted_seam_indices.contains(&seam.seam_idx)
            {
                continue;
            }
            if !seam.until.is_finite() || seam.until <= 0.0 {
                continue;
            }
            let Some((a, b)) = seam.curves else {
                continue;
            };
            runtime_curves.push(ActiveSeamCurve {
                seam_idx: pos,
                seam_id: seam.id,
                a,
                b,
                a_keys: seam.a_keys,
                b_keys: seam.b_keys,
                a_is_internal_line: &[],
                b_is_internal_line: &[],
                knots: &knots_per_seam[pos],
                until: seam.until.clamp(0.0, 1.0),
                torn: seam.torn,
            });
        }
        if !runtime_curves.is_empty() {
            let rt_extracted = extract_edge_links(&runtime_curves);
            let rt_overlapping = find_overlapping_edges(&rt_extracted.links);
            if !rt_overlapping.is_empty() {
                let rt_corefined = co_refine_1d(
                    &rt_extracted.links,
                    &rt_extracted.eps_alpha,
                    &rt_extracted.snap_alpha,
                    &rt_extracted.edge_len_m,
                    &rt_extracted.edge_canon_key,
                    &rt_overlapping,
                    MAX_CUTS_PER_EDGE,
                );
                if !rt_corefined.overflow_participants.is_empty() {
                    let offending: Vec<&str> = rt_corefined
                        .overflow_participants
                        .iter()
                        .map(|&(pos, _, _)| seams[pos].id)
                        .collect();
                    let err_msg = format_cut_overflow_error(&offending);
                    for &(pos, leaf_idx, is_b) in &rt_corefined.overflow_participants {
                        let seam = &seams[pos];
                        if let Some(key) = seam_leaf_key(seam, leaf_idx, is_b) {
                            report.record_cut_overflow(seam.seam_idx, key.clone(), &err_msg);
                        }
                    }
                }
            }
        }
    }

    // Never emit a non-fatal redundant-cycle advisory for any seam that already has a fatal
    // ownership conflict on another sub-interval (e.g. a contractive shifted self-cycle whose
    // bottom sub-interval has decayed below 10 µm while upper sub-intervals are rejected).
    if !report.boundary_conflicts.is_empty() && !report.redundant_cycles.is_empty() {
        let seam_id_by_idx: BTreeMap<usize, &str> =
            seams.iter().map(|s| (s.seam_idx, s.id)).collect();
        let conflict_ids: BTreeSet<&str> = report
            .boundary_conflicts
            .iter()
            .filter_map(|(idx, _)| seam_id_by_idx.get(idx).copied())
            .collect();
        report
            .redundant_cycles
            .retain(|cycle| cycle.iter().all(|id| !conflict_ids.contains(id.as_str())));
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mesh;
    use glam::DVec2;

    fn mesh_from_uvs(uvs: &[[f64; 2]]) -> Mesh {
        let n = uvs.len();
        Mesh {
            uv: uvs.iter().map(|&[x, y]| DVec2::new(x, y)).collect(),
            triangles: vec![],
            hinges: vec![],
            rest_area: vec![0.01; n],
            masses: vec![0.01; n],
            pins: vec![None; n],
        }
    }

    fn key(panel: &str, edge: &str) -> BoundaryKey {
        (panel.into(), format!("edge:{edge}"))
    }

    #[test]
    fn collinear_internal_lines_distinct_partners_allowed() {
        // Panel P has canonical mesh edge (0, 1) shared by two distinct collinear internal lines
        // L1 and L2; panel Q has edge (2, 3); panel R has edge (4, 5).
        let mesh = mesh_from_uvs(&[
            [0.0, 0.0],
            [0.4, 0.0],
            [0.0, 0.1],
            [0.4, 0.1],
            [0.0, 0.2],
            [0.4, 0.2],
        ]);
        let p_l1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let p_l2 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let q_edge = BoundaryCurve::new(&mesh, vec![2, 3], [0.0, 1.0], false).unwrap();
        let r_edge = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();

        let refs0 = vec![(key("P", "L1"), [0.0, 1.0]), (key("Q", "e"), [0.0, 1.0])];
        let a0 = vec![key("P", "L1")];
        let b0 = vec![key("Q", "e")];
        let refs1 = vec![(key("P", "L2"), [0.0, 1.0]), (key("R", "e"), [0.0, 1.0])];
        let a1 = vec![key("P", "L2")];
        let b1 = vec![key("R", "e")];

        let report = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p_l1, &q_edge)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p_l2, &r_edge)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(
            report.compile_error.is_none(),
            "distinct partners on collinear lines must be allowed: {:?}",
            report.compile_error
        );
        assert!(report.boundary_conflicts.is_empty());
        assert!(report.redundant_cycles.is_empty());

        // Partial staggered overlap on collinear lines to distinct partners is also valid.
        let p_l1_part = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 0.7], false).unwrap();
        let q_part = BoundaryCurve::new(&mesh, vec![2, 3], [0.0, 0.7], false).unwrap();
        let p_l2_part = BoundaryCurve::new(&mesh, vec![0, 1], [0.3, 1.0], false).unwrap();
        let r_part = BoundaryCurve::new(&mesh, vec![4, 5], [0.3, 1.0], false).unwrap();
        let refs0p = vec![(key("P", "L1"), [0.0, 0.7]), (key("Q", "e"), [0.0, 0.7])];
        let refs1p = vec![(key("P", "L2"), [0.3, 1.0]), (key("R", "e"), [0.3, 1.0])];
        let partial_report = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0p,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p_l1_part, &q_part)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1p,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p_l2_part, &r_part)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(partial_report.compile_error.is_none());
        assert!(partial_report.boundary_conflicts.is_empty());
    }

    #[test]
    fn collinear_internal_lines_same_partner_and_self_sewn_rejected() {
        let mesh = mesh_from_uvs(&[
            [0.0, 0.0],
            [0.4, 0.0],
            [0.0, 0.1],
            [0.4, 0.1],
            [0.0, 0.2],
            [0.4, 0.2],
        ]);
        let p_l1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let p_l2 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
        let q_edge = BoundaryCurve::new(&mesh, vec![2, 3], [0.0, 1.0], false).unwrap();

        // 1. Two collinear internal lines P.L1 and P.L2 sewn to the SAME partner Q.e.
        let refs0 = vec![(key("P", "L1"), [0.0, 1.0]), (key("Q", "e"), [0.0, 1.0])];
        let a0 = vec![key("P", "L1")];
        let b0 = vec![key("Q", "e")];
        let refs1 = vec![(key("P", "L2"), [0.0, 1.0]), (key("Q", "e"), [0.0, 1.0])];
        let a1 = vec![key("P", "L2")];
        let b1 = vec![key("Q", "e")];
        let same_partner = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p_l1, &q_edge)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p_l2, &q_edge)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(same_partner.compile_error.is_some());
        assert!(
            same_partner
                .boundary_conflicts
                .contains(&(0, key("P", "L1")))
        );
        assert!(
            same_partner
                .boundary_conflicts
                .contains(&(1, key("P", "L2")))
        );
        assert!(
            same_partner
                .boundary_conflicts
                .contains(&(0, key("Q", "e")))
        );
        assert!(
            same_partner
                .boundary_conflicts
                .contains(&(1, key("Q", "e")))
        );

        // 2. Overlap on P's collinear edge ONLY while Q touches (either-side rule on Level 2).
        let p1_half = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 0.5], false).unwrap();
        let q1_half = BoundaryCurve::new(&mesh, vec![2, 3], [0.0, 0.5], false).unwrap();
        let p2_over = BoundaryCurve::new(&mesh, vec![0, 1], [0.49, 1.0], false).unwrap();
        let q2_half = BoundaryCurve::new(&mesh, vec![2, 3], [0.5, 1.0], false).unwrap();
        let refs0h = vec![(key("P", "L1"), [0.0, 0.5]), (key("Q", "e"), [0.0, 0.5])];
        let refs1o = vec![(key("P", "L2"), [0.49, 1.0]), (key("Q", "e"), [0.5, 1.0])];
        let either_side = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0h,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p1_half, &q1_half)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1o,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p2_over, &q2_half)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(either_side.compile_error.is_some());
        assert!(
            either_side
                .boundary_conflicts
                .contains(&(0, key("P", "L1")))
        );
        assert!(
            either_side
                .boundary_conflicts
                .contains(&(1, key("P", "L2")))
        );

        // 3. Touching on BOTH sides on collinear lines to the same partner is allowed.
        let p2_touch = BoundaryCurve::new(&mesh, vec![0, 1], [0.5, 1.0], false).unwrap();
        let refs1t = vec![(key("P", "L2"), [0.5, 1.0]), (key("Q", "e"), [0.5, 1.0])];
        let touching = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0h,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p1_half, &q1_half)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1t,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p2_touch, &q2_half)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(touching.compile_error.is_none());
        assert!(touching.boundary_conflicts.is_empty());

        // 4. 1-seam collinear self-sew P.L1 <-> P.L2 (distinct BoundaryKeys, same mesh edge).
        let self_refs = vec![(key("P", "L1"), [0.0, 1.0]), (key("P", "L2"), [0.0, 1.0])];
        let self_a = vec![key("P", "L1")];
        let self_b = vec![key("P", "L2")];
        let self_sewn = validate_ownership(&[OwnershipSeam {
            seam_idx: 0,
            id: "self",
            valid_refs: &self_refs,
            a_keys: &self_a,
            b_keys: &self_b,
            curves: Some((&p_l1, &p_l2)),
            notches: &[],
            until: 1.0,
            torn: &[],
        }]);
        assert!(self_sewn.compile_error.is_some());
        assert!(self_sewn.boundary_conflicts.contains(&(0, key("P", "L1"))));
        assert!(self_sewn.boundary_conflicts.contains(&(0, key("P", "L2"))));

        // 5. 1-seam intra-side collinear overlap: side A = [P.L1, P.L2], side B = [Q.e, R.e].
        let r_edge = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();
        let chain_a = BoundaryCurve::concatenate(vec![p_l1.clone(), p_l2.clone()], false).unwrap();
        let chain_b = BoundaryCurve::concatenate(vec![q_edge, r_edge], false).unwrap();
        let chain_refs = vec![
            (key("P", "L1"), [0.0, 1.0]),
            (key("P", "L2"), [0.0, 1.0]),
            (key("Q", "e"), [0.0, 1.0]),
            (key("R", "e"), [0.0, 1.0]),
        ];
        let chain_a_keys = vec![key("P", "L1"), key("P", "L2")];
        let chain_b_keys = vec![key("Q", "e"), key("R", "e")];
        let intra_side = validate_ownership(&[OwnershipSeam {
            seam_idx: 0,
            id: "chain-self",
            valid_refs: &chain_refs,
            a_keys: &chain_a_keys,
            b_keys: &chain_b_keys,
            curves: Some((&chain_a, &chain_b)),
            notches: &[],
            until: 1.0,
            torn: &[],
        }]);
        assert!(intra_side.compile_error.is_some());
        assert!(intra_side.boundary_conflicts.contains(&(0, key("P", "L1"))));
        assert!(intra_side.boundary_conflicts.contains(&(0, key("P", "L2"))));
    }

    #[test]
    fn collinear_internal_lines_respect_eps_alpha_on_short_refined_edge() {
        // Boundary P has total length 1.0 with a short refined middle mesh edge (1, 2) of
        // delta_k = 5e-5 (< 1e-4), so eps_alpha((1, 2)) = (1e-12 / 5e-5).min(1e-4) = 2e-8.
        let mesh = mesh_from_uvs(&[
            [0.0, 0.0],
            [0.499_975, 0.0],
            [0.500_025, 0.0],
            [1.0, 0.0],
            [0.0, 0.1],
            [1.0, 0.1],
        ]);
        let a0 = vec![key("P", "L1")];
        let b0 = vec![key("Q", "e")];
        let a1 = vec![key("P", "L2")];
        let b1 = vec![key("Q", "e")];

        // Sub-EPS boundary rounding (5e-13 on total length 1.0 -> 1e-8 < eps_alpha = 2e-8)
        // must NOT falsely reject abutting collinear seams.
        let p1 = BoundaryCurve::new(&mesh, vec![0, 1, 2, 3], [0.0, 0.5], false).unwrap();
        let q1 = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 0.5], false).unwrap();
        let p2_ok = BoundaryCurve::new(&mesh, vec![0, 1, 2, 3], [0.5 - 5e-13, 1.0], false).unwrap();
        let q2 = BoundaryCurve::new(&mesh, vec![4, 5], [0.5, 1.0], false).unwrap();
        let refs0 = vec![(key("P", "L1"), [0.0, 0.5]), (key("Q", "e"), [0.0, 0.5])];
        let refs1_ok = vec![
            (key("P", "L2"), [0.5 - 5e-13, 1.0]),
            (key("Q", "e"), [0.5, 1.0]),
        ];
        let ok_report = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p1, &q1)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1_ok,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p2_ok, &q2)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(
            ok_report.compile_error.is_none(),
            "sub-EPS rounding on short refined edge should not trip Level 2: {:?}",
            ok_report.compile_error
        );

        // Genuine overlap (5e-10 -> delta_alpha = 1e-5 >> eps_alpha = 2e-8) MUST reject.
        let p2_bad =
            BoundaryCurve::new(&mesh, vec![0, 1, 2, 3], [0.5 - 5e-10, 1.0], false).unwrap();
        let refs1_bad = vec![
            (key("P", "L2"), [0.5 - 5e-10, 1.0]),
            (key("Q", "e"), [0.5, 1.0]),
        ];
        let bad_report = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0,
                a_keys: &a0,
                b_keys: &b0,
                curves: Some((&p1, &q1)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1_bad,
                a_keys: &a1,
                b_keys: &b1,
                curves: Some((&p2_bad, &q2)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(bad_report.compile_error.is_some());
        assert!(bad_report.boundary_conflicts.contains(&(0, key("P", "L1"))));
        assert!(bad_report.boundary_conflicts.contains(&(1, key("P", "L2"))));
    }

    #[test]
    fn collinear_internal_lines_enforce_global_eight_layer_cap() {
        // Host edge (0, 1) has distinct collinear line names L0..L7 sewn to distinct partner edges,
        // so the per-BoundaryKey local cap never fires; the global 1D canonical-edge cap must still
        // allow 7 partners (8 layers) and reject 8 partners (9 layers).
        let mut uvs = vec![[0.0, 0.0], [0.4, 0.0]];
        for p in 0..8 {
            let y = 0.1 * (p + 1) as f64;
            uvs.push([0.0, y]);
            uvs.push([0.4, y]);
        }
        let mesh = mesh_from_uvs(&uvs);

        let build = |partners: usize| {
            let mut curves = Vec::new();
            let mut refs = Vec::new();
            let mut a_keys = Vec::new();
            let mut b_keys = Vec::new();
            let mut ids = Vec::new();
            for i in 0..partners {
                let a = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 1.0], false).unwrap();
                let b = BoundaryCurve::new(&mesh, vec![2 + 2 * i, 3 + 2 * i], [0.0, 1.0], false)
                    .unwrap();
                let ka = key("P", &format!("L{i}"));
                let kb = key(&format!("Q{i}"), "e");
                refs.push(vec![(ka.clone(), [0.0, 1.0]), (kb.clone(), [0.0, 1.0])]);
                a_keys.push(vec![ka]);
                b_keys.push(vec![kb]);
                curves.push((a, b));
                ids.push(format!("s{i}"));
            }
            let inputs: Vec<OwnershipSeam<'_>> = (0..partners)
                .map(|i| OwnershipSeam {
                    seam_idx: i,
                    id: &ids[i],
                    valid_refs: &refs[i],
                    a_keys: &a_keys[i],
                    b_keys: &b_keys[i],
                    curves: Some((&curves[i].0, &curves[i].1)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                })
                .collect();
            validate_ownership(&inputs)
        };

        let eight_layers = build(7);
        assert!(
            eight_layers.compile_error.is_none(),
            "8-layer collinear stack should pass: {:?}",
            eight_layers.compile_error
        );
        assert!(eight_layers.boundary_conflicts.is_empty());

        let nine_layers = build(8);
        assert!(nine_layers.compile_error.is_some());
        assert_eq!(nine_layers.boundary_conflicts.len(), 16);
    }

    #[test]
    fn single_seam_folded_edge_survives_unrelated_multilayer_seam() {
        // Panel F folds one coarse mesh edge (0, 1) onto itself on disjoint halves
        // [0.0, 0.5] <-> [0.5, 1.0] reversed. Meanwhile an unrelated 3-layer star on
        // H (2, 3), A (4, 5), B (6, 7) activates 1D co-refinement. The unrelated fold
        // must remain valid and not be misclassified as a shifted self-cycle.
        let mesh = mesh_from_uvs(&[
            [0.0, 0.0],
            [0.4, 0.0],
            [0.0, 0.1],
            [0.4, 0.1],
            [0.0, 0.2],
            [0.4, 0.2],
            [0.0, 0.3],
            [0.4, 0.3],
        ]);
        let fold_a = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 0.5], false).unwrap();
        let fold_b = BoundaryCurve::new(&mesh, vec![0, 1], [0.5, 1.0], true).unwrap();
        let h = BoundaryCurve::new(&mesh, vec![2, 3], [0.0, 1.0], false).unwrap();
        let a = BoundaryCurve::new(&mesh, vec![4, 5], [0.0, 1.0], false).unwrap();
        let b = BoundaryCurve::new(&mesh, vec![6, 7], [0.0, 1.0], false).unwrap();

        let refs_fold = vec![(key("F", "top"), [0.0, 0.5]), (key("F", "top"), [0.5, 1.0])];
        let a_fold = vec![key("F", "top")];
        let b_fold = vec![key("F", "top")];
        let refs_ha = vec![(key("H", "e"), [0.0, 1.0]), (key("A", "e"), [0.0, 1.0])];
        let a_ha = vec![key("H", "e")];
        let b_ha = vec![key("A", "e")];
        let refs_hb = vec![(key("H", "e"), [0.0, 1.0]), (key("B", "e"), [0.0, 1.0])];
        let a_hb = vec![key("H", "e")];
        let b_hb = vec![key("B", "e")];

        let report = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "fold",
                valid_refs: &refs_fold,
                a_keys: &a_fold,
                b_keys: &b_fold,
                curves: Some((&fold_a, &fold_b)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "ha",
                valid_refs: &refs_ha,
                a_keys: &a_ha,
                b_keys: &b_ha,
                curves: Some((&h, &a)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 2,
                id: "hb",
                valid_refs: &refs_hb,
                a_keys: &a_hb,
                b_keys: &b_hb,
                curves: Some((&h, &b)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(
            report.compile_error.is_none(),
            "valid single-seam self-fold alongside unrelated 3-layer stack must pass: {:?}",
            report.compile_error
        );
        assert!(report.boundary_conflicts.is_empty());
    }

    #[test]
    fn micro_edge_below_1e8_1e12_touch_passes_rule1b_and_rule2_level2_even_with_active_stack() {
        // Host boundary of length 1.0 m has a delta_k = 5e-9 micro-edge (1, 2) next to 0.5 m
        // macro-edges (0, 1) and (2, 3), plus an unrelated 3-layer stack on (8, 9)/(10, 11)/(12, 13)
        // forcing Rule 1 Part B and Rule 2 Level 2 to execute on every edge.
        let mesh = mesh_from_uvs(&[
            [0.0, 0.0],        // 0
            [0.5, 0.0],        // 1
            [0.5 + 5e-9, 0.0], // 2
            [1.0, 0.0],        // 3
            [0.0, 0.1],        // 4 (P start)
            [0.5, 0.1],        // 5 (P mid)
            [1.0, 0.1],        // 6 (P end)
            [0.0, 0.2],        // 7 (unused spacer)
            [0.0, 0.3],        // 8 (S_host start)
            [0.4, 0.3],        // 9 (S_host end)
            [0.0, 0.4],        // 10 (S_a start)
            [0.4, 0.4],        // 11 (S_a end)
            [0.0, 0.5],        // 12 (S_b start)
            [0.4, 0.5],        // 13 (S_b end)
        ]);
        let s_host = BoundaryCurve::new(&mesh, vec![8, 9], [0.0, 1.0], false).unwrap();
        let s_a = BoundaryCurve::new(&mesh, vec![10, 11], [0.0, 1.0], false).unwrap();
        let s_b = BoundaryCurve::new(&mesh, vec![12, 13], [0.0, 1.0], false).unwrap();
        let refs_sa = vec![(key("SH", "e"), [0.0, 1.0]), (key("SA", "e"), [0.0, 1.0])];
        let a_sa = vec![key("SH", "e")];
        let b_sa = vec![key("SA", "e")];
        let refs_sb = vec![(key("SH", "e"), [0.0, 1.0]), (key("SB", "e"), [0.0, 1.0])];
        let a_sb = vec![key("SH", "e")];
        let b_sb = vec![key("SB", "e")];

        for (dir_label, verts, split) in [
            ("asc", vec![0, 1, 2, 3], 0.5 + 2.5e-9),
            ("desc", vec![3, 2, 1, 0], 0.5 - 2.5e-9),
        ] {
            // 1. Rule 2 Level 2 (same partner P, 1.0e-12 touch inside 5e-9 micro-edge).
            let h1 = BoundaryCurve::new(&mesh, verts.clone(), [0.0, split], false).unwrap();
            let h2 =
                BoundaryCurve::new(&mesh, verts.clone(), [split - 1.0e-12, 1.0], false).unwrap();
            let p1 = BoundaryCurve::new(&mesh, vec![4, 5, 6], [0.0, split], false).unwrap();
            let p2 = BoundaryCurve::new(&mesh, vec![4, 5, 6], [split, 1.0], false).unwrap();
            let refs0 = vec![(key("H", "e"), [0.0, split]), (key("P", "e"), [0.0, split])];
            let refs1 = vec![
                (key("H", "e"), [split - 1.0e-12, 1.0]),
                (key("P", "e"), [split, 1.0]),
            ];
            let a_h = vec![key("H", "e")];
            let b_p = vec![key("P", "e")];
            let ok_c1 = validate_ownership(&[
                OwnershipSeam {
                    seam_idx: 0,
                    id: "s0",
                    valid_refs: &refs0,
                    a_keys: &a_h,
                    b_keys: &b_p,
                    curves: Some((&h1, &p1)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
                OwnershipSeam {
                    seam_idx: 1,
                    id: "s1",
                    valid_refs: &refs1,
                    a_keys: &a_h,
                    b_keys: &b_p,
                    curves: Some((&h2, &p2)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
                OwnershipSeam {
                    seam_idx: 2,
                    id: "sa",
                    valid_refs: &refs_sa,
                    a_keys: &a_sa,
                    b_keys: &b_sa,
                    curves: Some((&s_host, &s_a)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
                OwnershipSeam {
                    seam_idx: 3,
                    id: "sb",
                    valid_refs: &refs_sb,
                    a_keys: &a_sb,
                    b_keys: &b_sb,
                    curves: Some((&s_host, &s_b)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
            ]);
            assert!(
                ok_c1.compile_error.is_none(),
                "{dir_label}: C1 1e-12 touch on delta_k=5e-9 micro-edge must pass Rule 2 Level 2: {:?}",
                ok_c1.compile_error
            );

            // 2. Rule 1 Part B (single-seam self-fold, 1.0e-12 touch inside 5e-9 micro-edge).
            let h2_rev =
                BoundaryCurve::new(&mesh, verts.clone(), [split - 1.0e-12, 1.0], true).unwrap();
            let refs_fold = vec![
                (key("H", "e"), [0.0, split]),
                (key("H", "e"), [split - 1.0e-12, 1.0]),
            ];
            let ok_c2 = validate_ownership(&[
                OwnershipSeam {
                    seam_idx: 0,
                    id: "fold",
                    valid_refs: &refs_fold,
                    a_keys: &a_h,
                    b_keys: &a_h,
                    curves: Some((&h1, &h2_rev)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
                OwnershipSeam {
                    seam_idx: 1,
                    id: "sa",
                    valid_refs: &refs_sa,
                    a_keys: &a_sa,
                    b_keys: &b_sa,
                    curves: Some((&s_host, &s_a)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
                OwnershipSeam {
                    seam_idx: 2,
                    id: "sb",
                    valid_refs: &refs_sb,
                    a_keys: &a_sb,
                    b_keys: &b_sb,
                    curves: Some((&s_host, &s_b)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
            ]);
            assert!(
                ok_c2.compile_error.is_none(),
                "{dir_label}: C2 1e-12 touch on delta_k=5e-9 micro-edge must pass Rule 1 Part B: {:?}",
                ok_c2.compile_error
            );

            // 3. Negative control: genuine 1e-10 overlap on collinear lines over the 5e-9 micro-edge
            // MUST still be rejected by Rule 2 Level 2 (and Rule 1 Part B).
            let h2_bad =
                BoundaryCurve::new(&mesh, verts.clone(), [split - 1.0e-10, 1.0], false).unwrap();
            let a_l1 = vec![key("H", "L1")];
            let a_l2 = vec![key("H", "L2")];
            let refs0_col = vec![
                (key("H", "L1"), [0.0, split]),
                (key("P", "e"), [0.0, split]),
            ];
            let refs1_bad = vec![
                (key("H", "L2"), [split - 1.0e-10, 1.0]),
                (key("P", "e"), [split, 1.0]),
            ];
            let bad_c1 = validate_ownership(&[
                OwnershipSeam {
                    seam_idx: 0,
                    id: "s0",
                    valid_refs: &refs0_col,
                    a_keys: &a_l1,
                    b_keys: &b_p,
                    curves: Some((&h1, &p1)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
                OwnershipSeam {
                    seam_idx: 1,
                    id: "s1",
                    valid_refs: &refs1_bad,
                    a_keys: &a_l2,
                    b_keys: &b_p,
                    curves: Some((&h2_bad, &p2)),
                    notches: &[],
                    until: 1.0,
                    torn: &[],
                },
            ]);
            assert!(
                bad_c1.compile_error.is_some(),
                "{dir_label}: genuine 1e-10 overlap on 5e-9 micro-edge must be rejected by Rule 2 Level 2"
            );

            let refs_fold_bad = vec![
                (key("H", "L1"), [0.0, split]),
                (key("H", "L2"), [split - 1.0e-10, 1.0]),
            ];
            let bad_c2 = validate_ownership(&[OwnershipSeam {
                seam_idx: 0,
                id: "fold_bad",
                valid_refs: &refs_fold_bad,
                a_keys: &a_l1,
                b_keys: &a_l2,
                curves: Some((&h1, &h2_bad)),
                notches: &[],
                until: 1.0,
                torn: &[],
            }]);
            assert!(
                bad_c2.compile_error.is_some(),
                "{dir_label}: genuine 1e-10 self-overlap on 5e-9 micro-edge must be rejected by Rule 1 Part B"
            );
        }
    }

    #[test]
    fn per_link_overlap_slack_decouples_unequal_collinear_lines() {
        // Review L1 reproducer 1 (`PROBE_UNEQUAL_COLLINEAR`):
        // L_short1 = [0.0, 0.5 + 5e-11] and L_short2 = [0.5, 1.0] share a 10 mm canonical edge
        // (0, 1) (delta_k = 1.0) with an unrelated 2.0 m collinear line L_long (delta_k = 5e-3)
        // sewn to BG. Adding s_bg must NEVER widen L_short1/L_short2's tolerance or hide their
        // 5e-11 overlap.
        let mesh = mesh_from_uvs(&[
            [0.0, 0.0],  // 0: start of shared 10 mm edge
            [0.01, 0.0], // 1: end of shared 10 mm edge
            [2.0, 0.0],  // 2: end of 2.0 m L_long
            [0.0, 0.2],  // 3: P start
            [0.01, 0.2], // 4: P end
            [0.0, 0.4],  // 5: BG start
            [2.0, 0.4],  // 6: BG end
        ]);
        let l_short1 = BoundaryCurve::new(&mesh, vec![0, 1], [0.0, 0.5 + 5e-11], false).unwrap();
        let l_short2 = BoundaryCurve::new(&mesh, vec![0, 1], [0.5, 1.0], false).unwrap();
        let l_long = BoundaryCurve::new(&mesh, vec![0, 1, 2], [0.0, 1.0], false).unwrap();
        let p_1 = BoundaryCurve::new(&mesh, vec![3, 4], [0.0, 0.5], false).unwrap();
        let p_2 = BoundaryCurve::new(&mesh, vec![3, 4], [0.5, 1.0], false).unwrap();
        let bg = BoundaryCurve::new(&mesh, vec![5, 6], [0.0, 1.0], false).unwrap();

        let refs1 = vec![
            (key("H", "L_short1"), [0.0, 0.5 + 5e-11]),
            (key("P", "e"), [0.0, 0.5]),
        ];
        let refs2 = vec![
            (key("H", "L_short2"), [0.5, 1.0]),
            (key("P", "e"), [0.5, 1.0]),
        ];
        let refs_bg = vec![
            (key("H", "L_long"), [0.0, 1.0]),
            (key("BG", "e"), [0.0, 1.0]),
        ];
        let k_s1 = vec![key("H", "L_short1")];
        let k_s2 = vec![key("H", "L_short2")];
        let k_long = vec![key("H", "L_long")];
        let k_p = vec![key("P", "e")];
        let k_bg = vec![key("BG", "e")];

        let make_s1 = || OwnershipSeam {
            seam_idx: 0,
            id: "s1",
            valid_refs: &refs1,
            a_keys: &k_s1,
            b_keys: &k_p,
            curves: Some((&l_short1, &p_1)),
            notches: &[],
            until: 1.0,
            torn: &[],
        };
        let make_s2 = || OwnershipSeam {
            seam_idx: 1,
            id: "s2",
            valid_refs: &refs2,
            a_keys: &k_s2,
            b_keys: &k_p,
            curves: Some((&l_short2, &p_2)),
            notches: &[],
            until: 1.0,
            torn: &[],
        };
        let s_bg = OwnershipSeam {
            seam_idx: 2,
            id: "s_bg",
            valid_refs: &refs_bg,
            a_keys: &k_long,
            b_keys: &k_bg,
            curves: Some((&l_long, &bg)),
            notches: &[],
            until: 1.0,
            torn: &[],
        };

        let alone = validate_ownership(&[make_s1(), make_s2()]);
        assert!(
            alone.compile_error.is_some(),
            "s1/s2 overlap alone must fail"
        );
        let with_bg = validate_ownership(&[make_s1(), make_s2(), s_bg]);
        assert_eq!(
            with_bg.compile_error, alone.compile_error,
            "unrelated L_long background seam must not widen L_short1/L_short2 tolerance"
        );

        // Also verify find_overlapping_edges cannot be shadowed when a coarser-eps link
        // slightly extends past a tighter-eps link (Pareto frontier test):
        // Use a 200 m L_very_long (delta_k = 5e-5, eps ~ 2e-8) covering [0.0, 0.5 + 1e-8] on (0, 1),
        // l_narrow covering [0.5 - 5e-9, 0.5 + 5e-9] (len 1e-8 < 2e-8, eps ~ 1e-12), and
        // l_short2 covering [0.5, 1.0] (eps ~ 1e-12). Neither l_narrow nor l_short2 exceeds
        // L_very_long's 2e-8 slack, yet l_narrow and l_short2 overlap by 5e-9 >> 1e-12.
        let mesh_frontier = mesh_from_uvs(&[
            [0.0, 0.0],   // 0
            [0.01, 0.0],  // 1
            [200.0, 0.0], // 2
            [0.0, 0.2],   // 3
            [0.01, 0.2],  // 4
            [0.0, 0.4],   // 5
            [200.0, 0.4], // 6
        ]);
        let l_bg_partial = BoundaryCurve::new(
            &mesh_frontier,
            vec![0, 1, 2],
            [0.0, (0.5 + 1e-8) * 5e-5],
            false,
        )
        .unwrap();
        let l_narrow =
            BoundaryCurve::new(&mesh_frontier, vec![0, 1], [0.5 - 5e-9, 0.5 + 5e-9], false)
                .unwrap();
        let l_short2_f = BoundaryCurve::new(&mesh_frontier, vec![0, 1], [0.5, 1.0], false).unwrap();
        let p_1_f = BoundaryCurve::new(&mesh_frontier, vec![3, 4], [0.0, 0.5], false).unwrap();
        let p_2_f = BoundaryCurve::new(&mesh_frontier, vec![3, 4], [0.5, 1.0], false).unwrap();
        let bg_f = BoundaryCurve::new(&mesh_frontier, vec![5, 6], [0.0, 1.0], false).unwrap();
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                seam_id: "bg_partial",
                a: &l_bg_partial,
                b: &bg_f,
                a_keys: &k_long,
                b_keys: &k_bg,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "narrow",
                a: &l_narrow,
                b: &p_1_f,
                a_keys: &k_s1,
                b_keys: &k_p,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 2,
                seam_id: "s2",
                a: &l_short2_f,
                b: &p_2_f,
                a_keys: &k_s2,
                b_keys: &k_p,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];
        let extracted = extract_edge_links(&active);
        let ov = find_overlapping_edges(&extracted.links);
        assert!(
            ov.contains(&(0, 1)),
            "coarser-eps L_long span must not shadow tighter-eps overlap on (0, 1)"
        );
    }

    #[test]
    fn synthetic_sub_1e12_delta_k_caps_overlap_eps_below_edge_length() {
        // Review L1 reproducer 2 (`PROBE_DELTA_K_6E13`):
        // 2000 consecutive 6e-12 m micro-edges on a 10 m curve (delta_k = 6e-13) with L1 != L2
        // overlapping across 1.2e-9 normalized parameter (1.2e-8 m).
        let n_micro = 2000usize;
        let micro_len = 6e-12;
        let mut uvs = Vec::with_capacity(n_micro + 6);
        uvs.push([0.0, 0.0]); // 0
        let x_start = 5.0;
        for i in 0..=n_micro {
            uvs.push([x_start + (i as f64) * micro_len, 0.0]); // 1 ..= n_micro + 1
        }
        uvs.push([10.0, 0.0]); // n_micro + 2
        let p0 = uvs.len();
        uvs.push([0.0, 1.0]);
        let p1 = uvs.len();
        uvs.push([10.0, 1.0]);
        let mesh = mesh_from_uvs(&uvs);

        let verts: Vec<usize> = (0..=(n_micro + 2)).collect();
        // Micro-edges span [0.5, 0.5 + 2000 * 6e-13] = [0.5, 0.5 + 1.2e-9].
        let micro_lo = 0.5;
        let micro_hi = 0.5 + (n_micro as f64) * 6e-13;
        let c_l1 = BoundaryCurve::new(&mesh, verts.clone(), [0.0, micro_hi], false).unwrap();
        let c_l2 = BoundaryCurve::new(&mesh, verts.clone(), [micro_lo, 1.0], false).unwrap();
        let c_l2_rev = BoundaryCurve::new(&mesh, verts, [micro_lo, 1.0], true).unwrap();
        let c_p1 = BoundaryCurve::new(&mesh, vec![p0, p1], [0.0, 0.5], false).unwrap();
        let c_p2 = BoundaryCurve::new(&mesh, vec![p0, p1], [0.5, 1.0], false).unwrap();

        let k_l1 = vec![key("H", "L1")];
        let k_l2 = vec![key("H", "L2")];
        let k_p = vec![key("P", "e")];
        let knots = [[0.0, 0.0], [1.0, 1.0]];
        let active = [
            ActiveSeamCurve {
                seam_idx: 0,
                seam_id: "s0",
                a: &c_l1,
                b: &c_p1,
                a_keys: &k_l1,
                b_keys: &k_p,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
            ActiveSeamCurve {
                seam_idx: 1,
                seam_id: "s1",
                a: &c_l2,
                b: &c_p2,
                a_keys: &k_l2,
                b_keys: &k_p,
                a_is_internal_line: &[true],
                b_is_internal_line: &[false],
                knots: &knots,
                until: 1.0,
                torn: &[],
            },
        ];
        let extracted = extract_edge_links(&active);
        assert!(
            extracted
                .links
                .iter()
                .all(|l| l.overlap_eps_a < 1.0 && l.overlap_eps_b < 1.0),
            "every per-link overlap_eps must be strictly < 1.0"
        );
        let ov = find_overlapping_edges(&extracted.links);
        assert!(
            !ov.is_empty(),
            "full-edge overlaps on delta_k=6e-13 micro-edges must be detected"
        );

        let refs0 = vec![
            (key("H", "L1"), [0.0, micro_hi]),
            (key("P", "e"), [0.0, 0.5]),
        ];
        let refs1 = vec![
            (key("H", "L2"), [micro_lo, 1.0]),
            (key("P", "e"), [0.5, 1.0]),
        ];
        let res_col = validate_ownership(&[
            OwnershipSeam {
                seam_idx: 0,
                id: "s0",
                valid_refs: &refs0,
                a_keys: &k_l1,
                b_keys: &k_p,
                curves: Some((&c_l1, &c_p1)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
            OwnershipSeam {
                seam_idx: 1,
                id: "s1",
                valid_refs: &refs1,
                a_keys: &k_l2,
                b_keys: &k_p,
                curves: Some((&c_l2, &c_p2)),
                notches: &[],
                until: 1.0,
                torn: &[],
            },
        ]);
        assert!(
            res_col.compile_error.is_some(),
            "Rule 2 Level 2 must reject 1.2e-9 overlap across delta_k=6e-13 micro-edges"
        );

        let refs_fold = vec![
            (key("H", "L1"), [0.0, micro_hi]),
            (key("H", "L2"), [micro_lo, 1.0]),
        ];
        let res_fold = validate_ownership(&[OwnershipSeam {
            seam_idx: 0,
            id: "fold",
            valid_refs: &refs_fold,
            a_keys: &k_l1,
            b_keys: &k_l2,
            curves: Some((&c_l1, &c_l2_rev)),
            notches: &[],
            until: 1.0,
            torn: &[],
        }]);
        assert!(
            res_fold.compile_error.is_some(),
            "Rule 1 Part B must reject 1.2e-9 self-overlap across delta_k=6e-13 micro-edges"
        );
    }
}
