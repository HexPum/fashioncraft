//! Read-only authored sewing diagnostics. No simulation state or solver is used.
use super::{
    BoundaryCurve, BoundaryKey, BoundaryRef, CompiledSeam, OwnershipSeam, SeamSpec, Side,
    boundary_key, format_redundant_cycle_warning, validate_ownership,
};
use crate::garment::{GarmentTemplate, template::CompiledGarment};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    pub code: &'static str,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Segment {
    pub panel_id: String,
    pub edge: Option<String>,
    /// Used only when edge is absent, matching the compiler's legacy rules.
    pub rectangle_side: Option<Side>,
    /// None denotes a non-finite authored range, not an untrimmed boundary.
    pub range: Option<[f64; 2]>,
    pub reversed: bool,
    pub length_m: Option<f64>,
    pub errors: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Interval {
    /// Normalized cumulative arclength on the two directed sewing chains.
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub lengths_m: [f64; 2],
    /// B minus A: positive means B has more material in this interval.
    pub difference_m: f64,
    pub requires_easing: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SeamAudit {
    /// Document order disambiguates duplicate (invalid) seam IDs in a report.
    pub seam_index: usize,
    pub seam_id: String,
    pub a: Vec<Segment>,
    pub b: Vec<Segment>,
    pub reverse_b: bool,
    pub allow_ease: bool,
    pub lengths_m: Option<[f64; 2]>,
    pub difference_m: Option<f64>,
    pub intervals: Vec<Interval>,
    pub errors: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Endpoint {
    pub seam_index: usize,
    pub seam_id: String,
    pub side: &'static str,
    pub segment_index: usize,
    pub edge: Option<String>,
    pub rectangle_side: Option<Side>,
    /// Parameter on the original directed boundary, before reversal.
    pub boundary_parameter: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Junction {
    pub panel_id: String,
    pub material_position_m: [f64; 2],
    /// Number of distinct authored seam records incident at this endpoint.
    pub degree: usize,
    pub endpoints: Vec<Endpoint>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SewingAudit {
    pub format: &'static str,
    pub version: u32,
    pub geometry_basis: &'static str,
    pub valid: bool,
    pub seams: Vec<SeamAudit>,
    /// Exact shared material endpoints, not crossings or physical contacts.
    pub junctions: Vec<Junction>,
    /// Non-fatal construction advisories (e.g., redundant unshifted seam cycles).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Diagnostic>,
}

fn diagnostic(code: &'static str, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code,
        message: message.into(),
    }
}

fn curve(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    r: &BoundaryRef,
) -> Result<BoundaryCurve, String> {
    if template.version == 1 && r.edge.is_some() {
        return Err("Named boundaries require template version 2".into());
    }
    let i = template
        .panels
        .iter()
        .position(|p| p.id == r.panel)
        .ok_or_else(|| format!("Missing seam panel {}", r.panel))?;
    let vertices = if let Some(edge) = &r.edge {
        garment.panels[i]
            .boundaries
            .get(edge)
            .cloned()
            .ok_or_else(|| format!("Unknown boundary {edge} on {}", r.panel))?
    } else {
        if template.panels[i].polygon.is_some() {
            return Err("Polygon seam requires a named edge".into());
        }
        template.panels[i].boundary_vertices(r.side, garment.panels[i].vertices.start)
    };
    BoundaryCurve::new(&garment.mesh, vertices, r.range, r.reversed)
}

type Endpoints = BTreeMap<(String, u64, u64), Vec<Endpoint>>;

struct AuditedSide {
    segments: Vec<Segment>,
    chain: Option<BoundaryCurve>,
    valid_refs: Vec<(BoundaryKey, [f64; 2])>,
    leaf_keys: Vec<BoundaryKey>,
}

fn side(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
    spec: &SeamSpec,
    index: usize,
    b: bool,
    endpoints: &mut Endpoints,
) -> AuditedSide {
    let mut segments = Vec::new();
    let mut curves = Vec::new();
    let mut valid_refs = Vec::new();
    let mut leaf_keys = Vec::new();
    for (segment_index, r) in spec.side(b).enumerate() {
        let mut segment = Segment {
            panel_id: r.panel.clone(),
            edge: r.edge.clone(),
            rectangle_side: r.edge.is_none().then_some(r.side),
            range: r.range.iter().all(|v| v.is_finite()).then_some(r.range),
            reversed: r.reversed,
            length_m: None,
            errors: vec![],
        };
        let key = boundary_key(r);
        match curve(template, garment, r) {
            Ok(c) => {
                segment.length_m = Some(c.length);
                valid_refs.push((key.clone(), r.range));
                leaf_keys.push(key);
                for end in [0., 1.] {
                    let p = c
                        .point(end)
                        .into_iter()
                        .map(|(v, w)| garment.mesh.uv[v] * w)
                        .sum::<glam::DVec2>();
                    // Canonicalize signed zero; do not snap nearby but distinct endpoints.
                    let bits = |v: f64| {
                        if v == 0. {
                            0.0f64.to_bits()
                        } else {
                            v.to_bits()
                        }
                    };
                    endpoints
                        .entry((r.panel.clone(), bits(p.x), bits(p.y)))
                        .or_default()
                        .push(Endpoint {
                            seam_index: index,
                            seam_id: spec.id.clone(),
                            side: if b { "b" } else { "a" },
                            segment_index,
                            edge: r.edge.clone(),
                            rectangle_side: r.edge.is_none().then_some(r.side),
                            boundary_parameter: r.range[usize::from((end == 1.) ^ r.reversed)],
                        });
                }
                curves.push(c);
            }
            Err(e) => segment.errors.push(diagnostic("invalid_reference", e)),
        }
        segments.push(segment);
    }
    let chain = if curves.len() == segments.len() {
        match BoundaryCurve::concatenate(curves, b && spec.reverse_b) {
            Ok(chain) => {
                if b && spec.reverse_b {
                    leaf_keys.reverse();
                }
                Some(chain)
            }
            Err(error) => {
                segments[0].errors.push(diagnostic("invalid_chain", error));
                leaf_keys.clear();
                None
            }
        }
    } else {
        leaf_keys.clear();
        None
    };
    AuditedSide {
        segments,
        chain,
        valid_refs,
        leaf_keys,
    }
}

/// Compile material geometry once, then diagnose seams independently.
/// Invalid material geometry or excessive structural counts are fatal; invalid
/// sewing produces a report with valid=false. Input and physics are unchanged.
pub fn report(template: &GarmentTemplate) -> Result<SewingAudit, String> {
    let max_seams = crate::garment::template::MAX_SEAMS;
    if template.seams.len() > max_seams {
        return Err(format!(
            "Sewing audit supports at most {max_seams} seams, matching the compiler"
        ));
    }
    let max_segments = crate::garment::template::MAX_TOTAL_SEAM_SEGMENTS;
    let total_seam_segments = template.seams.iter().try_fold(0usize, |acc, s| {
        acc.checked_add(2)
            .and_then(|n| n.checked_add(s.a_tail.len()))
            .and_then(|n| n.checked_add(s.b_tail.len()))
    });
    if total_seam_segments.is_none_or(|n| n > max_segments) {
        return Err(format!(
            "Sewing audit supports at most {max_segments} total seam segments, matching the compiler"
        ));
    }
    let mut geometry = template.clone();
    geometry.seams.clear();
    // What the document keeps by seam id is checked against the seams, which are not here.
    geometry.seam_tears.clear();
    geometry.seam_strengths.clear();
    geometry.inactive_seams.clear();
    geometry.seam_folds.clear();
    geometry.seam_zippers.clear();
    let (garment, used_ogc_rescue) = geometry.compile_with_ogc_rescue_flag(true)?;
    let (audit, active_compile_would_fail) = audit_against_garment(template, &garment);
    if used_ogc_rescue && active_compile_would_fail {
        // Mirror GarmentTemplate::compile_with_mesh_budget's single order-independent
        // garment-level legacy retry when OGC arrangement rescue caused a seam failure.
        let (legacy_garment, _) = geometry.compile_with_ogc_rescue_flag(false)?;
        return Ok(audit_against_garment(template, &legacy_garment).0);
    }
    Ok(audit)
}

fn audit_against_garment(
    template: &GarmentTemplate,
    garment: &CompiledGarment,
) -> (SewingAudit, bool) {
    let mut seams = Vec::new();
    let mut active_compile_would_fail = false;
    let mut endpoints = Endpoints::new();
    let mut ids: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let unsewn: BTreeSet<&str> = template
        .deactivated_panels
        .iter()
        .filter(|d| d.sewing)
        .map(|d| d.panel.as_str())
        .collect();
    struct OwnedAuditSeam<'a> {
        seam_idx: usize,
        id: &'a str,
        suppressed: bool,
        valid_refs: Vec<(BoundaryKey, [f64; 2])>,
        a_keys: Vec<BoundaryKey>,
        b_keys: Vec<BoundaryKey>,
        curves: Option<(BoundaryCurve, BoundaryCurve)>,
        notches: &'a [[f64; 2]],
        until: f64,
        torn: Vec<[f64; 2]>,
    }
    let mut owned_seams: Vec<OwnedAuditSeam<'_>> = Vec::with_capacity(template.seams.len());
    let mut seam_segment_errors_fatal: Vec<bool> = Vec::with_capacity(template.seams.len());
    let mut inactive_seam_warnings: Vec<Diagnostic> = Vec::new();
    for (index, spec) in template.seams.iter().enumerate() {
        let mut item = SeamAudit {
            seam_index: index,
            seam_id: spec.id.clone(),
            a: vec![],
            b: vec![],
            reverse_b: spec.reverse_b,
            allow_ease: spec.allow_ease,
            lengths_m: None,
            difference_m: None,
            intervals: vec![],
            errors: vec![],
        };
        ids.entry(&spec.id).or_default().push(index);
        if spec.id.is_empty()
            || spec.id.len() > 80
            || !spec
                .id
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || v == b'_' || v == b'-')
        {
            item.errors.push(diagnostic(
                "invalid_id",
                "Seam ID must contain 1..80 ASCII letters, digits, '_' or '-'",
            ));
        }
        if spec.a_tail.len() >= 128 || spec.b_tail.len() >= 128 {
            item.errors.push(diagnostic(
                "too_many_segments",
                "Sewing side needs 1..128 segments",
            ));
            active_compile_would_fail = true;
            seam_segment_errors_fatal.push(true);
            seams.push(item);
            continue;
        }
        let side_a = side(template, garment, spec, index, false, &mut endpoints);
        let side_b = side(template, garment, spec, index, true, &mut endpoints);
        let suppressed = template.inactive_seams.contains(&spec.id)
            || spec.references().any(|r| unsewn.contains(r.panel.as_str()));
        let closed = template.seam_zippers.get(&spec.id).map_or(1., |z| z.closed);
        let is_active = !suppressed && closed > 1e-9;
        let v1_named_edge = template.version == 1 && spec.references().any(|r| r.edge.is_some());
        let segment_errors_fatal = is_active || v1_named_edge;
        item.a = side_a.segments;
        item.b = side_b.segments;
        let has_segment_errors = item.a.iter().chain(&item.b).any(|r| !r.errors.is_empty());
        if segment_errors_fatal && has_segment_errors {
            active_compile_would_fail = true;
        }
        let mut valid_refs = side_a.valid_refs;
        valid_refs.extend(side_b.valid_refs);
        let curves = if let (Some(a), Some(b)) = (side_a.chain, side_b.chain) {
            let lengths = [a.length, b.length];
            item.lengths_m = Some(lengths);
            item.difference_m = Some(lengths[1] - lengths[0]);
            if let Err(e) = CompiledSeam::compile_until_ref(spec, &a, &b, 1., &[]) {
                if is_active {
                    item.errors.push(diagnostic("invalid_correspondence", e));
                    active_compile_would_fail = true;
                } else {
                    inactive_seam_warnings.push(diagnostic(
                        "inactive_invalid_correspondence",
                        format!(
                            "Inactive or open seam {} ({:.6}, {:.6} m) would fail if reactivated or closed: {e}",
                            spec.id, lengths[0], lengths[1]
                        ),
                    ));
                }
            }
            // Inspect the same correspondence even when explicit easing is
            // missing. This local copy never changes the authored seam policy.
            let mut measured = spec.clone();
            measured.allow_ease = true;
            if CompiledSeam::compile_until_ref(&measured, &a, &b, 1., &[]).is_ok() {
                let knots: Vec<_> = std::iter::once([0., 0.])
                    .chain(spec.notches.iter().copied())
                    .chain(std::iter::once([1., 1.]))
                    .collect();
                for k in knots.windows(2) {
                    let la = lengths[0] * (k[1][0] - k[0][0]);
                    let lb = lengths[1] * (k[1][1] - k[0][1]);
                    item.intervals.push(Interval {
                        a: [k[0][0], k[1][0]],
                        b: [k[0][1], k[1][1]],
                        lengths_m: [la, lb],
                        difference_m: lb - la,
                        requires_easing: (la - lb).abs() > 1e-8 * la.max(lb),
                    });
                }
            }
            Some((a, b))
        } else {
            if !segment_errors_fatal && has_segment_errors {
                let seg_errors: Vec<&str> = item
                    .a
                    .iter()
                    .chain(&item.b)
                    .flat_map(|r| r.errors.iter())
                    .map(|d| d.message.as_str())
                    .collect();
                let detail = if seg_errors.len() == 1 {
                    seg_errors[0].to_string()
                } else {
                    format!(
                        "{} (+{} more segment error{})",
                        seg_errors[0],
                        seg_errors.len() - 1,
                        if seg_errors.len() == 2 { "" } else { "s" }
                    )
                };
                inactive_seam_warnings.push(diagnostic(
                    "inactive_invalid_reference",
                    format!(
                        "Inactive or open seam {} has an invalid boundary reference or chain that would fail if reactivated or closed: {detail}",
                        spec.id
                    ),
                ));
            }
            None
        };
        let until = template
            .seam_zippers
            .get(&spec.id)
            .map(|z| z.closed)
            .filter(|c| c.is_finite() && (0.0..=1.0).contains(c))
            .unwrap_or(1.0);
        let torn: Vec<[f64; 2]> = template
            .seam_tears
            .get(&spec.id)
            .map(|list| {
                list.iter()
                    .copied()
                    .filter(|[lo, hi]| {
                        lo.is_finite()
                            && hi.is_finite()
                            && (0.0..=1.0).contains(lo)
                            && (0.0..=1.0).contains(hi)
                            && hi - lo >= 1e-6
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (a_keys, b_keys) = if curves.is_some() {
            (side_a.leaf_keys, side_b.leaf_keys)
        } else {
            (Vec::new(), Vec::new())
        };
        owned_seams.push(OwnedAuditSeam {
            seam_idx: index,
            id: &spec.id,
            suppressed,
            valid_refs,
            a_keys,
            b_keys,
            curves,
            notches: &spec.notches,
            until,
            torn,
        });
        seam_segment_errors_fatal.push(segment_errors_fatal);
        seams.push(item);
    }
    for indices in ids.values().filter(|v| v.len() > 1) {
        for &i in indices {
            seams[i]
                .errors
                .push(diagnostic("duplicate_id", "Seam ID occurs more than once"));
        }
    }
    let ownership_inputs: Vec<OwnershipSeam<'_>> = owned_seams
        .iter()
        .filter(|s| !s.suppressed)
        .map(|s| OwnershipSeam {
            seam_idx: s.seam_idx,
            id: s.id,
            valid_refs: &s.valid_refs,
            a_keys: &s.a_keys,
            b_keys: &s.b_keys,
            curves: s.curves.as_ref().map(|(a, b)| (a, b)),
            notches: s.notches,
            until: s.until,
            torn: &s.torn,
        })
        .collect();
    let ownership = validate_ownership(&ownership_inputs);
    if ownership.compile_error.is_some() {
        active_compile_would_fail = true;
    }
    // At most one "overlapping_ownership" diagnostic per (seam_index, BoundaryKey).
    for (i, key) in ownership.boundary_conflicts {
        let message = if ownership.cut_overflow_conflicts.contains(&(i, key.clone()))
            && let Some(ref overflow_msg) = ownership.cut_overflow_error
        {
            overflow_msg.clone()
        } else {
            let (ref panel, ref boundary) = key;
            format!("Overlapping sewing intervals on {panel} / {boundary}")
        };
        seams[i]
            .errors
            .push(diagnostic("overlapping_ownership", message));
    }
    let active_redundant_cycles = ownership.redundant_cycles;
    let mut inactive_seam_cycles: BTreeSet<(&str, Vec<String>)> = BTreeSet::new();
    let mut deactivated_panel_cycles: BTreeSet<(&str, Vec<String>)> = BTreeSet::new();
    let mut inactive_conflict_seams: BTreeMap<usize, Option<String>> = BTreeMap::new();
    let mut deactivated_conflict_panels: BTreeMap<&str, Option<String>> = BTreeMap::new();
    if owned_seams.iter().any(|s| s.suppressed) {
        fn make_input<'a>(s: &'a OwnedAuditSeam<'a>) -> OwnershipSeam<'a> {
            OwnershipSeam {
                seam_idx: s.seam_idx,
                id: s.id,
                valid_refs: &s.valid_refs,
                a_keys: &s.a_keys,
                b_keys: &s.b_keys,
                curves: s.curves.as_ref().map(|(a, b)| (a, b)),
                notches: s.notches,
                until: s.until,
                torn: &s.torn,
            }
        }
        let active_len = ownership_inputs.len();
        let mut trial_inputs = ownership_inputs;

        // Per-seam trial: emit one `inactive_overlapping_ownership` warning for each suppressed
        // seam that would conflict if it became active (active seams + that one seam). A seam
        // that is both inactive and on a deactivated piece, or spans two deactivated pieces,
        // is still checked and warned here if it would conflict when active. Any new cycle
        // closed only by reactivating this seam is recorded separately as a hypothetical
        // `inactive_redundant_seam_cycle` warning instead of polluting active warnings.
        for s in owned_seams.iter().filter(|s| s.suppressed) {
            trial_inputs.push(make_input(s));
            let trial = validate_ownership(&trial_inputs);
            trial_inputs.truncate(active_len);

            if trial
                .boundary_conflicts
                .iter()
                .any(|&(seam_idx, _)| seam_idx == s.seam_idx)
            {
                let cut_msg = if trial
                    .cut_overflow_conflicts
                    .iter()
                    .any(|&(seam_idx, _)| seam_idx == s.seam_idx)
                {
                    trial.cut_overflow_error
                } else {
                    None
                };
                inactive_conflict_seams.insert(s.seam_idx, cut_msg);
            } else {
                for cycle in trial.redundant_cycles {
                    if !active_redundant_cycles.contains(&cycle) {
                        inactive_seam_cycles.insert((s.id, cycle));
                    }
                }
            }
        }

        // Per-deactivated-piece trial: emit one warning per deactivated panel (`sewing: true`),
        // naming the panel, when reactivating that panel alone (active seams + all seams that
        // panel's reactivation would activate) would fail ownership validation. Reactivating
        // several deactivated panels simultaneously is a documented limit not checked here.
        let seam_trial_cycle_sets: BTreeSet<Vec<String>> = inactive_seam_cycles
            .iter()
            .map(|(_, c)| c.clone())
            .collect();
        for &panel in &unsewn {
            let mut piece_seam_indices: BTreeSet<usize> = BTreeSet::new();
            for s in owned_seams.iter().filter(|s| s.suppressed) {
                let spec = &template.seams[s.seam_idx];
                if template.inactive_seams.contains(&spec.id) {
                    continue;
                }
                let touches_panel = spec.references().any(|r| r.panel == panel);
                let blocked_by_other = spec
                    .references()
                    .any(|r| r.panel != panel && unsewn.contains(r.panel.as_str()));
                if touches_panel && !blocked_by_other {
                    piece_seam_indices.insert(s.seam_idx);
                    trial_inputs.push(make_input(s));
                }
            }
            if !piece_seam_indices.is_empty() {
                let trial = validate_ownership(&trial_inputs);
                if trial
                    .boundary_conflicts
                    .iter()
                    .any(|&(seam_idx, _)| piece_seam_indices.contains(&seam_idx))
                {
                    let cut_msg = if trial
                        .cut_overflow_conflicts
                        .iter()
                        .any(|&(seam_idx, _)| piece_seam_indices.contains(&seam_idx))
                    {
                        trial.cut_overflow_error
                    } else {
                        None
                    };
                    deactivated_conflict_panels.insert(panel, cut_msg);
                } else {
                    for cycle in trial.redundant_cycles {
                        if !active_redundant_cycles.contains(&cycle)
                            && !seam_trial_cycle_sets.contains(&cycle)
                        {
                            deactivated_panel_cycles.insert((panel, cycle));
                        }
                    }
                }
            }
            trial_inputs.truncate(active_len);
        }
    }
    let mut warnings: Vec<Diagnostic> = active_redundant_cycles
        .iter()
        .map(|cycle| {
            diagnostic(
                "redundant_seam_cycle",
                format_redundant_cycle_warning(cycle),
            )
        })
        .collect();
    for (seam_id, cycle) in inactive_seam_cycles {
        warnings.push(diagnostic(
            "inactive_redundant_seam_cycle",
            format!(
                "Reactivating inactive or deactivated seam {seam_id} would form a redundant seam cycle ({}); star topology is recommended",
                cycle.join(", ")
            ),
        ));
    }
    for (panel, cycle) in deactivated_panel_cycles {
        warnings.push(diagnostic(
            "inactive_redundant_seam_cycle",
            format!(
                "Reactivating deactivated panel {panel} would form a redundant seam cycle ({}); star topology is recommended",
                cycle.join(", ")
            ),
        ));
    }
    for (seam_idx, cut_msg) in inactive_conflict_seams {
        let id = &template.seams[seam_idx].id;
        let message = if let Some(msg) = cut_msg {
            format!(
                "Inactive or deactivated seam {id} would exceed the co-refinement cut budget if reactivated: {msg}"
            )
        } else {
            format!(
                "Inactive or deactivated seam {id} would conflict with seam ownership if reactivated"
            )
        };
        warnings.push(diagnostic("inactive_overlapping_ownership", message));
    }
    for (panel, cut_msg) in deactivated_conflict_panels {
        let message = if let Some(msg) = cut_msg {
            format!(
                "Reactivating deactivated panel {panel} would exceed the co-refinement cut budget: {msg}"
            )
        } else {
            format!("Reactivating deactivated panel {panel} would conflict with seam ownership")
        };
        warnings.push(diagnostic("inactive_overlapping_ownership", message));
    }
    warnings.extend(inactive_seam_warnings);
    let junctions = endpoints
        .into_iter()
        .filter_map(|((panel_id, x, y), endpoints)| {
            let degree = endpoints
                .iter()
                .map(|e| e.seam_index)
                .collect::<BTreeSet<_>>()
                .len();
            (degree >= 2).then_some(Junction {
                panel_id,
                material_position_m: [f64::from_bits(x), f64::from_bits(y)],
                degree,
                endpoints,
            })
        })
        .collect();
    let valid = seams
        .iter()
        .zip(&seam_segment_errors_fatal)
        .all(|(s, &seg_fatal)| {
            s.errors.is_empty()
                && (!seg_fatal || s.a.iter().chain(&s.b).all(|r| r.errors.is_empty()))
        });
    (
        SewingAudit {
            format: "fashioncraft-sewing-audit",
            version: 1,
            geometry_basis: "compiled_material_rest_boundaries",
            valid,
            seams,
            junctions,
            warnings,
        },
        active_compile_would_fail,
    )
}
