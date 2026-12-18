//! Exact engines for what an agent would otherwise do by placing raw coordinates or dragging
//! the mouse: the model says what it wants in centimetres and FashionCraft works out every
//! point, seam and 3D position. A patch pocket, a band collar and a placket from a few
//! numbers; a segment bent by its bulge; internal lines, buttons and buttonholes; pieces moved
//! or turned on the board or in 3D.
//!
//! Like `agent_ops`, everything here reads the document alone and returns the command that
//! makes the change, so it can be tested without a window. Several changes that belong
//! together become one undo step: the window applies the list of commands one after another
//! and records them as one change, so pieces keep their drape.
use crate::agent_ops::{cm, find_piece};
use crate::authoring::{self, Command};
use crate::garment::{
    CompiledGarment, GarmentTemplate,
    graphics::{GraphicPlacement, GraphicSide},
    lines2d,
    seam::{BoundaryRef, Side},
    template::{Panel, PanelWrap},
    trims::{self, Trim, TrimKind},
};
use glam::{DQuat, DVec2, DVec3};
use serde_json::{Value, json};

/// A change ready to apply, what to say once it is done, and where a new piece starts in 3D.
pub struct Build {
    /// The edits, in order; the window records them as one undo step.
    pub commands: Vec<Command>,
    /// New pieces' names (id, name), given as they are installed.
    pub names: Vec<(String, String)>,
    pub done: String,
    pub history_name: &'static str,
    /// The new piece and how to lay it on the drape, when the change adds one.
    pub lay: Option<Lay>,
}

/// How a new piece starts in 3D, on the garment as it is draped now.
#[derive(Clone, Debug)]
pub enum Lay {
    /// Flat on `host`: the new piece's material point `p` lies on the host's
    /// `offset + turn(p)`, where `turn` takes x to `along` (a unit vector) and y a quarter turn
    /// on from it.
    Over {
        piece: String,
        host: String,
        offset: DVec2,
        along: DVec2,
    },
    /// Standing up along a chain of outline segments, as a collar on a neckline: the new
    /// piece's x runs along the chain, its bottom edge (y = `height`) on it.
    Up {
        piece: String,
        chain: Vec<BoundaryRef>,
        /// Where each segment of the chain starts on its piece (material coordinates), so its
        /// cloth points can be put in the segment's own direction.
        starts: Vec<DVec2>,
        height: f64,
    },
    /// Hanging down from a chain of outline segments, as a ruffle from a hem: the new piece's
    /// top edge (y = 0) on the chain, `fullness` times longer than it, so it starts already
    /// gathered in folds `fold` apart (world metres along the chain) and the eased seam only
    /// holds them.
    Down {
        piece: String,
        chain: Vec<BoundaryRef>,
        starts: Vec<DVec2>,
        fullness: f64,
        fold: f64,
    },
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("'{key}' is missing"))
}
fn number(args: &Value, key: &str) -> Result<f64, String> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("'{key}' is missing or not a number"))
}
fn optional(args: &Value, key: &str) -> Option<f64> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}
/// `[x, y]` in cm, as metres.
fn pair(v: &Value) -> Option<DVec2> {
    Some(DVec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?) / 100.)
}
fn triple(v: &Value) -> Option<DVec3> {
    Some(
        DVec3::new(
            v.get(0)?.as_f64()?,
            v.get(1)?.as_f64()?,
            v.get(2)?.as_f64()?,
        ) / 100.,
    )
}

fn segment(panel: &Panel, name: &str) -> Result<(usize, DVec2, DVec2), String> {
    let polygon = panel
        .polygon
        .as_ref()
        .ok_or_else(|| format!("Piece '{}' has no editable outline", panel.id))?;
    let i = polygon
        .edges
        .iter()
        .position(|e| e == name)
        .ok_or_else(|| {
            format!(
                "Piece '{}' has no segment '{name}'. Its segments are: {}",
                panel.id,
                polygon.edges.join(", ")
            )
        })?;
    let n = polygon.points.len();
    Ok((i, polygon.points[i], polygon.points[(i + 1) % n]))
}

/// Whether `p` is inside the closed outline `poly` (even-odd rule).
fn inside(poly: &[DVec2], p: DVec2) -> bool {
    let mut odd = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

fn whole(panel: &str, edge: &str, reversed: bool) -> BoundaryRef {
    BoundaryRef {
        reversed,
        panel: panel.to_owned(),
        side: Side::Top,
        edge: Some(edge.to_owned()),
        range: [0., 1.],
    }
}

/// Edits applied one after another to a copy of the document, to check each and to learn
/// the ids they make; the window then applies the same list as one undo step.
struct Steps {
    template: GarmentTemplate,
    commands: Vec<Command>,
}

impl Steps {
    fn new(template: &GarmentTemplate) -> Self {
        Self {
            template: template.clone(),
            commands: Vec::new(),
        }
    }
    fn push(&mut self, command: Command) -> Result<&GarmentTemplate, String> {
        self.template = authoring::apply(&self.template, command.clone())?.template;
        self.commands.push(command);
        Ok(&self.template)
    }
}

/// The edit a list of commands makes, applied one after another (as the window records
/// them), with `reset_simulation` set when any of them resets it.
pub fn compose(
    template: &GarmentTemplate,
    commands: &[Command],
) -> Result<authoring::Edit, String> {
    let mut edit: Option<authoring::Edit> = None;
    for c in commands {
        let base = edit.as_ref().map_or(template, |e| &e.template);
        let mut next = authoring::apply(base, c.clone())?;
        if let Some(previous) = &edit {
            next.reset_simulation |= previous.reset_simulation;
            next.dropped_archived_seams += previous.dropped_archived_seams;
        }
        edit = Some(next);
    }
    edit.ok_or_else(|| "Nothing to change".into())
}

/// Whether an edit's garment can start simulating from where the window would start it (the
/// drape of `draped` in `state` kept where the pieces are unchanged): the solver accepts the
/// start (no cloth inside cloth or the body), no two surfaces touch, and the `added` pieces
/// start at least a contact radius from the other cloth. Closer, the first steps press them
/// into it until the solver refuses to go on (two flat drafts of the same hip girth lie in
/// one plane, say).
pub fn starts_clear(
    edit: &authoring::Edit,
    added: &[String],
    draped: &CompiledGarment,
    state: &crate::model::State,
    body: &crate::avatar::SurfaceMesh,
    contact: &crate::ogc::OgcSettings,
) -> bool {
    use crate::ogc::{geometry, potential::Kind};
    let kept = edit.state_keeping_drape(draped, state);
    let garment = &edit.garment;
    let Ok(mut solver) =
        crate::vbd::VbdSolver::new(std::sync::Arc::new(garment.clone()), Some(body), &kept)
    else {
        return false;
    };
    let x = solver.world.positions(&kept.x);
    let Ok(found) = solver.world.detect(&x, 2. * contact.radius, contact) else {
        return false;
    };
    if found.minimum_distance <= 1e-6 {
        return false;
    }
    let cloth = garment.mesh.uv.len();
    let mut fresh = vec![false; cloth];
    for range in garment.panels.iter().filter(|r| added.contains(&r.id)) {
        fresh[range.vertices.clone()].fill(true);
    }
    let p = |v: usize| x[v].to_array();
    let gap = found
        .contacts
        .iter()
        .filter(|c| {
            let vs = &c.vertices[..c.count];
            vs.iter().all(|&v| v < cloth)
                && vs.iter().any(|&v| fresh[v])
                && vs.iter().any(|&v| !fresh[v])
        })
        .map(|c| {
            let [a, b, d, e] = c.vertices;
            match c.kind {
                Kind::PointPoint => x[a].distance(x[b]),
                Kind::PointEdge => geometry::point_edge_distance(p(a), p(b), p(d)),
                Kind::PointFace | Kind::PointTriangle => {
                    geometry::point_face_distance(p(a), p(b), p(d), p(e))
                }
                Kind::EdgeEdge | Kind::EdgeEdgeInterior | Kind::SegmentSegment => {
                    geometry::edge_edge_distance(p(a), p(b), p(d), p(e))
                }
            }
        })
        .fold(f64::INFINITY, f64::min);
    gap >= contact.radius
}

/// The fabric a drafted base is cut from: a t-shirt in jersey, a shirt, dress, skirt or
/// trousers in light woven cotton. Indicative values, as every preset's.
pub fn fabric_for(kind: &str) -> &'static crate::fabrics::FabricPreset {
    let id = if matches!(kind, "tshirt" | "t-shirt") {
        "jersey"
    } else {
        "cotton"
    };
    crate::fabrics::PRESETS
        .iter()
        .find(|p| p.id == id)
        .expect("the preset is listed")
}

/// Cuts every piece of a fresh draft from its kind's fabric ([`fabric_for`]), named as
/// set_fabric names a preset; returns the fabric's name.
pub fn cut_from_fitting_fabric(template: &mut GarmentTemplate, kind: &str) -> String {
    let preset = fabric_for(kind);
    let name = format!("{} (approx.)", preset.name);
    for fabric in &mut template.fabrics {
        fabric.name = name.clone();
        fabric.properties = preset.properties();
    }
    name
}

/// How far out, in metres, an added garment's pieces are tried, nearest first (see
/// [`wear_over`]).
pub const WEAR_PUSHES_M: [f64; 7] = [0., 0.01, 0.02, 0.03, 0.045, 0.06, 0.08];

/// A wrap whose axis runs within this cosine of vertical and within [`WRAP_BODY_AXIS_M`] of
/// the avatar's vertical axis goes round the body itself (a bodice, a collar round the neck),
/// not round a limb: [`wear_over`] widens it to move it out.
const WRAP_VERTICAL_COS: f64 = 0.95;
/// See [`WRAP_VERTICAL_COS`], metres.
const WRAP_BODY_AXIS_M: f64 = 0.12;

/// The gap on the 2D board, metres, between the garment there and one worn over it, which
/// [`wear_over`] lays out in a column to the right.
pub const WEAR_COLUMN_GAP_M: f64 = 0.15;

/// A second garment worn over what is on the avatar (a shirt with a skirt): `incoming`, a draft
/// arranged around the avatar, is added keeping that 3D arrangement (a paste would move it
/// aside), on a simulation layer outside every piece there, its pieces named after the garment
/// (`garment` "shirt": "shirt front"), once the garment there is draped (`draped_now`), and laid
/// out on the 2D board in a column to the right of the pieces there. Each new
/// piece but those wrapped round a limb moves out from the avatar's vertical axis
/// (through `axis`; a piece wrapped round the body by widening its wrap) by the least of
/// [`WEAR_PUSHES_M`] for which `starts_clear` accepts the edit
/// and its new pieces' ids (see [`starts_clear`], with the drape as it is now). With the
/// distance used; an error when none is far enough.
pub fn wear_over(
    current: &GarmentTemplate,
    incoming: &GarmentTemplate,
    garment: &str,
    axis: DVec3,
    draped_now: bool,
    starts_clear: &mut dyn FnMut(&authoring::Edit, &[String]) -> bool,
) -> Result<(Build, f64), String> {
    // Two garments laid out flat together close in on the body at once and catch on each
    // other; over a draped one, the new one settles on it.
    if !draped_now && !current.panels.is_empty() {
        return Err(format!(
            "The garment there is still laid out flat: simulate it first (5 to 10 s), then add \
             the {garment}, so it goes over it as it hangs"
        ));
    }
    let ids: Vec<String> = incoming.panels.iter().map(|p| p.id.clone()).collect();
    if ids.is_empty() {
        return Err(format!("The {garment} has no pieces"));
    }
    // Its own fabric, even when cut from the same preset as the garment there: a paste shares
    // a fabric with the same name and properties, and a colour for one would colour both.
    let mut incoming = incoming.clone();
    for fabric in &mut incoming.fabrics {
        let base = fabric.name.clone();
        let mut n = 1;
        while current.fabrics.iter().any(|f| f.name == fabric.name) {
            n += 1;
            fabric.name = if n == 2 {
                format!("{base}, {garment}")
            } else {
                format!("{base}, {garment} {n}")
            };
        }
    }
    let incoming = &incoming;
    // On the 2D board it goes in a column of its own, to the right of the pieces there and
    // level with their top, as a garment added from a file does: each layer reads apart.
    let center = match (
        authoring::clipboard::layout_bounds(incoming, &ids),
        authoring::clipboard::layout_bounds(
            current,
            &current
                .panels
                .iter()
                .map(|p| p.id.clone())
                .collect::<Vec<_>>(),
        ),
    ) {
        (Some((lo, hi)), Some((here_lo, here_hi))) => {
            DVec2::new(here_hi.x + WEAR_COLUMN_GAP_M, here_lo.y) + (hi - lo) * 0.5
        }
        _ => DVec2::ZERO,
    };
    let paste = Command::Paste {
        clipboard: authoring::clipboard::PatternClipboard::capture(incoming, &ids)?,
        center,
    };
    let before = current.panels.len();
    let pasted = authoring::apply(current, paste.clone())?.template;
    let new: Vec<String> = pasted.panels[before..]
        .iter()
        .map(|p| p.id.clone())
        .collect();
    // The paste moved the copy aside; it goes back where it was drafted.
    let back =
        incoming.panels[0].placement.translation - pasted.panels[before].placement.translation;
    let drafted = incoming.compile()?;
    let outward: Vec<DVec3> = incoming
        .panels
        .iter()
        .map(|p| {
            let centre = drafted
                .panels
                .iter()
                .find(|r| r.id == p.id)
                .filter(|r| !r.vertices.is_empty())
                .map_or(axis, |r| {
                    r.vertices
                        .clone()
                        .map(|v| drafted.initial_state.x[v])
                        .sum::<DVec3>()
                        / r.vertices.len() as f64
                });
            // A piece wrapped round a limb (a sleeve) stays where the draft put it: moved
            // sideways it sits off the arm, and as it falls it catches on it. One wrapped round
            // the body (see `round_the_body`) widens instead.
            if incoming.panel_wraps.contains_key(&p.id) {
                return DVec3::ZERO;
            }
            DVec3::new(centre.x - axis.x, 0., centre.z - axis.z).normalize_or_zero()
        })
        .collect();
    // Pieces wrapped round the body itself (a jacket's bodice, a collar round the neck) move
    // out by widening their wrap about the same axis: the piece moves out along its facing by
    // the push and the wrap's radius (and half width) grows by as much, so the section stays
    // centred where the draft put it.
    let round_the_body: Vec<Option<(crate::garment::template::Placement, PanelWrap)>> = incoming
        .panels
        .iter()
        .map(|p| {
            let wrap = *incoming.panel_wraps.get(&p.id)?;
            let rotation = p.placement.rotation();
            let along = rotation * DVec3::Y;
            let centre = p
                .placement
                .transform(DVec3::new(wrap.axis_x_m, 0., -wrap.radius_m));
            let off_axis = DVec3::new(centre.x - axis.x, 0., centre.z - axis.z).length();
            (along.y.abs() > WRAP_VERTICAL_COS && off_axis < WRAP_BODY_AXIS_M)
                .then(|| (p.placement.clone(), wrap))
        })
        .collect();
    let layer = current.panel_layers.values().max().map_or(1, |l| l + 1);
    let word = garment.to_lowercase();
    let names: Vec<(String, String)> = new
        .iter()
        .zip(&incoming.panels)
        .map(|(id, p)| {
            // "Tshirt front" becomes "t-shirt front", "Front" "t-shirt front".
            let name = p.name.to_lowercase();
            let compact = word.replace(['-', ' '], "");
            let name = if name.contains(&word) {
                name
            } else if name.contains(&compact) {
                name.replacen(&compact, &word, 1)
            } else {
                format!("{word} {name}")
            };
            (id.clone(), name)
        })
        .collect();
    for push in WEAR_PUSHES_M {
        let mut commands = vec![paste.clone()];
        commands.extend(
            new.iter()
                .zip(&outward)
                .zip(&round_the_body)
                .map(|((id, out), round)| match round {
                    Some((placement, wrap)) => {
                        let s = wrap.radius_m.signum();
                        let mut placement = placement.clone();
                        placement.translation += placement.rotation() * DVec3::Z * (s * push);
                        Command::Arrange {
                            panel: id.clone(),
                            placement,
                            wrap: Some(PanelWrap {
                                radius_m: s * (wrap.radius_m.abs() + push),
                                half_width_m: wrap.half_width_m.map(|a| a + push),
                                ..*wrap
                            }),
                        }
                    }
                    None => Command::PlaceGroup {
                        panels: vec![id.clone()],
                        pivot: DVec3::ZERO,
                        translation: back + *out * push,
                        rotation: DQuat::IDENTITY,
                    },
                }),
        );
        commands.push(Command::SetLayer {
            panels: new.clone(),
            layer,
        });
        let edit = compose(current, &commands)?;
        if starts_clear(&edit, &new) {
            let list: Vec<&str> = names.iter().map(|(_, n)| n.as_str()).collect();
            let done = format!(
                "Added the {garment} over the garment already there, on layer {layer} (outside \
                 it: where they touch, the {garment} gives way){}: {}. The pieces there keep \
                 their drape; simulate to drape the {garment} over them",
                if push > 0. {
                    format!(", {:.1} cm out so it starts clear of it", push * 100.)
                } else {
                    String::new()
                },
                list.join(", ")
            );
            return Ok((
                Build {
                    commands,
                    names,
                    done,
                    history_name: "Add garment",
                    lay: None,
                },
                push,
            ));
        }
    }
    Err(format!(
        "The {garment} would start inside the garment already there or the body even {:.0} cm \
         out from it. Take the other garment off first (save_project, then draft with mode \
         replace), or simulation.reset to lay everything out flat and try again",
        WEAR_PUSHES_M[WEAR_PUSHES_M.len() - 1] * 100.
    ))
}

/// The template a build's edits make (its new pieces named), for tests and checks.
pub fn applied(template: &GarmentTemplate, build: &Build) -> Result<GarmentTemplate, String> {
    let mut t = template.clone();
    for c in &build.commands {
        t = authoring::apply(&t, c.clone())?.template;
    }
    for (id, name) in &build.names {
        if let Some(p) = t.panels.iter_mut().find(|p| &p.id == id) {
            p.name = name.clone();
        }
    }
    Ok(t)
}

fn new_piece(before: &GarmentTemplate, after: &GarmentTemplate) -> Result<String, String> {
    after
        .panels
        .iter()
        .map(|p| p.id.clone())
        .find(|id| !before.panels.iter().any(|p| &p.id == id))
        .ok_or_else(|| "The piece was not created".into())
}

fn meshing(template: &GarmentTemplate) -> crate::garment::meshing::MeshingSettings {
    template
        .panels
        .iter()
        .find_map(|p| p.polygon.as_ref().map(|q| q.meshing_settings()))
        .unwrap_or_default()
}

/// Adds a rectangle `w` × `h` (edge_1 top, edge_2 right, edge_3 bottom, edge_4 left) of
/// `fabric` to the steps, beside the other pieces. Returns the new piece's id.
fn add_rectangle(steps: &mut Steps, w: f64, h: f64, fabric: &str) -> Result<String, String> {
    let before = steps.template.clone();
    let at = crate::agent_ops::free_board_spot(&before);
    let after = steps.push(Command::Polygon {
        points: vec![
            at,
            at + DVec2::new(w, 0.),
            at + DVec2::new(w, h),
            at + DVec2::new(0., h),
        ],
        tangents: vec![],
        meshing: meshing(&before),
        fabric: fabric.to_owned(),
        replace: false,
    })?;
    new_piece(&before, after)
}

/// Bend a segment so its middle moves `bulge_cm` outward (negative: inward), as dragging it
/// would: a smooth curve through both ends.
pub fn bend_segment(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let name = text(args, "segment")?;
    let (_, a, b) = segment(panel, name)?;
    let bulge = number(args, "bulge_cm")? / 100.;
    let length = a.distance(b);
    if bulge.abs() > length {
        return Err(format!(
            "A bulge of {:.1} cm on a {:.1} cm segment is surely a mistake",
            bulge * 100.,
            cm(length)
        ));
    }
    // Outlines turn counterclockwise, so (dy, -dx) points out of the piece. Both handles move
    // by d and the middle by 3/4 d.
    let d = (b - a) / length.max(1e-9);
    let outward = DVec2::new(d.y, -d.x);
    Ok(Build {
        commands: vec![Command::StyleLine {
            moves: vec![],
            bends: vec![(panel.id.clone(), name.to_owned(), outward * bulge * 4. / 3.)],
            scales: vec![],
        }],
        names: vec![],
        done: format!(
            "Bent {}.{name}: its middle moved {:.1} cm {}. Seams along it take up the length \
             difference",
            panel.id,
            bulge.abs() * 100.,
            if bulge >= 0. { "outward" } else { "inward" }
        ),
        history_name: "Bend segment",
        lay: None,
    })
}

/// An internal line through points in cm (a style line, a placement line, a fold).
pub fn internal_line(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let points: Vec<DVec2> = args
        .get("points_cm")
        .and_then(Value::as_array)
        .ok_or("points_cm: [[x, y], …] in cm, as piece_detail gives them")?
        .iter()
        .map(|p| pair(p).ok_or("Each point is [x, y] in cm"))
        .collect::<Result<_, _>>()?;
    if points.len() < 2 {
        return Err("An internal line needs at least two points".into());
    }
    let before: Vec<String> = panel
        .polygon
        .as_ref()
        .map(|q| q.lines.iter().map(|l| l.id.clone()).collect())
        .unwrap_or_default();
    let command = Command::InternalLine {
        panel: panel.id.clone(),
        tangents: vec![DVec2::ZERO; points.len()],
        points: points.clone(),
    };
    let after = authoring::apply(template, command.clone())?.template;
    let id = after
        .panels
        .iter()
        .find(|p| p.id == panel.id)
        .and_then(|p| p.polygon.as_ref())
        .and_then(|q| q.lines.iter().find(|l| !before.contains(&l.id)))
        .map(|l| l.id.clone())
        .unwrap_or_default();
    Ok(Build {
        commands: vec![command],
        names: vec![],
        done: format!(
            "Internal line {id} on {} through {} points; sew to it, fold it (edit SetLineFold) \
             or cut along it (command_run pattern.cut_and_sew)",
            panel.id,
            points.len()
        ),
        history_name: "Internal line",
        lay: None,
    })
}

/// Buttons or buttonholes on a piece, `count` of them `spacing_cm` apart from `at_cm`.
pub fn buttons(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let start = args
        .get("at_cm")
        .and_then(pair)
        .ok_or("at_cm: [x, y] of the first one, in cm on the piece")?;
    let count = args.get("count").and_then(Value::as_u64).unwrap_or(1) as usize;
    if !(1..=40).contains(&count) {
        return Err("count is 1 to 40".into());
    }
    let step = args
        .get("spacing_cm")
        .and_then(pair)
        .unwrap_or(DVec2::new(0., 0.08));
    let hole = match args.get("kind").and_then(Value::as_str).unwrap_or("button") {
        "button" => false,
        "buttonhole" => true,
        other => return Err(format!("kind '{other}': button or buttonhole")),
    };
    let size = optional(args, "size_cm").map_or(if hole { 0.018 } else { 0.015 }, |s| s / 100.);
    let vertical = args
        .get("vertical")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut steps = Steps::new(template);
    let mut ids = Vec::new();
    for k in 0..count {
        let c = start + step * k as f64;
        let id = (1..)
            .map(|n| format!("trim_{n}"))
            .find(|id| !steps.template.trims.iter().any(|x| &x.id == id))
            .unwrap_or_default();
        let half = if vertical {
            DVec2::new(0., size / 2.)
        } else {
            DVec2::new(size / 2., 0.)
        };
        let kind = if hole {
            TrimKind::Buttonhole {
                start_m: c - half,
                end_m: c + half,
                width_m: 0.004,
            }
        } else {
            TrimKind::Button {
                center_m: c,
                diameter_m: size,
            }
        };
        steps.push(Command::SetTrim {
            trim: Trim {
                id: id.clone(),
                panel_id: panel.id.clone(),
                kind,
            },
        })?;
        ids.push(id);
    }
    Ok(Build {
        commands: steps.commands,
        names: vec![],
        done: format!(
            "{count} {} on {} ({}), {:.1} cm{}. command_run trim.fasten buttons them to \
             the nearest buttonholes",
            if hole { "buttonhole(s)" } else { "button(s)" },
            panel.id,
            ids.join(", "),
            size * 100.,
            if hole { " long" } else { " across" }
        ),
        history_name: if hole { "Buttonholes" } else { "Buttons" },
        lay: None,
    })
}

/// The pieces an agent named (one `piece` or several `pieces`).
fn pieces(template: &GarmentTemplate, args: &Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if let Some(p) = args.get("piece").and_then(Value::as_str) {
        out.push(find_piece(template, p)?.id.clone());
    }
    for p in args
        .get("pieces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        out.push(find_piece(template, p.as_str().unwrap_or(""))?.id.clone());
    }
    out.dedup();
    if out.is_empty() {
        return Err("Name a piece (or pieces)".into());
    }
    Ok(out)
}

/// Move or turn pieces on the 2D board (their layout only; the cloth is not touched).
pub fn move_on_board(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let ids = pieces(template, args)?;
    let delta = args.get("move_cm").and_then(pair).unwrap_or(DVec2::ZERO);
    let turn = optional(args, "rotate_degrees").unwrap_or(0.);
    if delta == DVec2::ZERO && turn == 0. {
        return Err("Give move_cm [dx, dy] and/or rotate_degrees".into());
    }
    let commands: Vec<Command> = ids
        .iter()
        .map(|id| {
            let i = template
                .panels
                .iter()
                .position(|p| &p.id == id)
                .unwrap_or(0);
            Command::BoardTransform {
                panel: id.clone(),
                origin: authoring::layout(template, i) + delta,
                rotation_degrees: template.panels[i].layout_rotation_degrees + turn,
            }
        })
        .collect();
    let mut steps = Steps::new(template);
    for c in commands {
        steps.push(c)?;
    }
    Ok(Build {
        commands: steps.commands,
        names: vec![],
        done: format!(
            "Moved {} on the board by ({:.1}, {:.1}) cm{}",
            ids.join(", "),
            delta.x * 100.,
            delta.y * 100.,
            if turn != 0. {
                format!(" and turned it {turn:.0}° about its board origin")
            } else {
                String::new()
            }
        ),
        history_name: "Move on board",
        lay: None,
    })
}

/// Move or turn pieces in 3D about `pivot` (their centre as draped now), in world cm: x to
/// the avatar's left, y up, z to its front.
pub fn move_in_3d(template: &GarmentTemplate, args: &Value, pivot: DVec3) -> Result<Build, String> {
    let ids = pieces(template, args)?;
    let translation = args.get("move_cm").and_then(triple).unwrap_or(DVec3::ZERO);
    let degrees = optional(args, "rotate_degrees").unwrap_or(0.);
    let axis = match args.get("axis").and_then(Value::as_str).unwrap_or("y") {
        "x" => DVec3::X,
        "y" => DVec3::Y,
        "z" => DVec3::Z,
        other => return Err(format!("axis '{other}': x, y or z")),
    };
    if translation == DVec3::ZERO && degrees == 0. {
        return Err("Give move_cm [x, y, z] and/or rotate_degrees".into());
    }
    if translation.length() > 3. {
        return Err("A move of more than 3 m is surely a mistake".into());
    }
    Ok(Build {
        commands: vec![Command::PlaceGroup {
            panels: ids.clone(),
            pivot,
            translation,
            rotation: DQuat::from_axis_angle(axis, degrees.to_radians()),
        }],
        names: vec![],
        done: format!(
            "Moved {} in 3D by ({:.1}, {:.1}, {:.1}) cm{}. The drape restarts from there: \
             simulate",
            ids.join(", "),
            translation.x * 100.,
            translation.y * 100.,
            translation.z * 100.,
            if degrees != 0. {
                format!(
                    ", turned {degrees:.0}° about {}",
                    ["x", "y", "z"][axis.abs().max_position()]
                )
            } else {
                String::new()
            }
        ),
        history_name: "Move in 3D",
        lay: None,
    })
}

/// A garment detail from a few numbers: a patch pocket, a band collar or a placket, cut,
/// sewn and laid on the drape in one undo step.
pub fn add_detail(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    match text(args, "kind")? {
        "patch_pocket" => patch_pocket(template, args),
        "band_collar" => band_collar(template, args),
        "placket" => placket(template, args),
        "ruffle" => ruffle(template, args),
        other => Err(format!(
            "kind '{other}': patch_pocket, band_collar, placket or ruffle"
        )),
    }
}

fn patch_pocket(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let host = find_piece(template, text(args, "piece")?)?;
    let w = number(args, "width_cm")? / 100.;
    let h = number(args, "height_cm")? / 100.;
    if !(0.03..=0.6).contains(&w) || !(0.03..=0.6).contains(&h) {
        return Err("A pocket is 3 to 60 cm wide and tall".into());
    }
    let centre = args
        .get("centre_cm")
        .and_then(pair)
        .ok_or("centre_cm: [x, y] of the pocket's middle on the piece, cm (piece_detail)")?;
    let polygon = host
        .polygon
        .as_ref()
        .ok_or("The piece has no editable outline")?;
    let corner = centre - DVec2::new(w, h) / 2.;
    let corners = [
        corner,
        corner + DVec2::new(0., h),
        corner + DVec2::new(w, h),
        corner + DVec2::new(w, 0.),
    ];
    if !corners.iter().all(|c| inside(&polygon.points, *c)) {
        return Err(format!(
            "The pocket does not fit inside {} there: move centre_cm or make it smaller",
            host.id
        ));
    }
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Pocket")
        .to_owned();
    let mut steps = Steps::new(template);
    let pocket = add_rectangle(&mut steps, w, h, &host.fabric)?;
    // Where it is stitched on the piece: left side, bottom and right side, top left open.
    let lines_before: Vec<String> = polygon.lines.iter().map(|l| l.id.clone()).collect();
    let line = steps
        .push(Command::InternalLine {
            panel: host.id.clone(),
            points: corners.to_vec(),
            tangents: vec![DVec2::ZERO; 4],
        })?
        .panels
        .iter()
        .find(|p| p.id == host.id)
        .and_then(|p| p.polygon.as_ref())
        .and_then(|q| q.lines.iter().find(|l| !lines_before.contains(&l.id)))
        .map(|l| l.id.clone())
        .ok_or("The stitching line was not made")?;
    // The pocket's right, bottom and left run top right → bottom right → bottom left → top
    // left, the stitching line the other way round.
    steps.push(Command::SewChain {
        seam: None,
        a: vec![
            whole(&pocket, "edge_2", false),
            whole(&pocket, "edge_3", false),
            whole(&pocket, "edge_4", false),
        ],
        b: vec![whole(&host.id, &line, false)],
        reverse: true,
        ease: false,
    })?;
    Ok(Build {
        commands: steps.commands,
        names: vec![(pocket.clone(), name)],
        done: format!(
            "Patch pocket {pocket} ({:.1} × {:.1} cm) on {} centred at ({:.1}, {:.1}) cm, \
             stitched on three sides along {line}, open at the top. It starts on the piece as \
             draped now: simulate (its answer carries the check)",
            w * 100.,
            h * 100.,
            host.id,
            centre.x * 100.,
            centre.y * 100.
        ),
        history_name: "Patch pocket",
        lay: Some(Lay::Over {
            piece: pocket,
            host: host.id.clone(),
            offset: corner,
            along: DVec2::X,
        }),
    })
}

/// The segments an agent named, in order, each turned to continue the one before.
/// Outline points that are one point of the garment: the same point, or the ends of whole
/// one-to-one seams sewn together (a shoulder seam joins the front's and the back's neck
/// corners). Each point maps to a representative.
fn sewn_points(
    template: &GarmentTemplate,
) -> std::collections::BTreeMap<(String, usize), (String, usize)> {
    use std::collections::BTreeMap;
    let mut parent: BTreeMap<(String, usize), (String, usize)> = BTreeMap::new();
    fn find(
        parent: &mut BTreeMap<(String, usize), (String, usize)>,
        p: (String, usize),
    ) -> (String, usize) {
        let mut root = p.clone();
        while let Some(up) = parent.get(&root).filter(|u| **u != root) {
            root = up.clone();
        }
        if root != p {
            parent.insert(p, root.clone());
        }
        root
    }
    let ends = |r: &BoundaryRef| -> Option<[(String, usize); 2]> {
        let panel = template.panels.iter().find(|p| p.id == r.panel)?;
        let (i, ..) = segment(panel, r.edge.as_deref()?).ok()?;
        let n = panel.polygon.as_ref()?.points.len();
        let whole = r.range[0] <= 1e-6 && r.range[1] >= 1. - 1e-6;
        whole.then(|| [(r.panel.clone(), i), (r.panel.clone(), (i + 1) % n)])
    };
    for seam in template
        .seams
        .iter()
        .filter(|s| s.a_tail.is_empty() && s.b_tail.is_empty())
    {
        let (Some([a0, a1]), Some([b0, b1])) = (ends(&seam.a), ends(&seam.b)) else {
            continue;
        };
        let pairs = if seam.reverse_b {
            [(a0, b1), (a1, b0)]
        } else {
            [(a0, b0), (a1, b1)]
        };
        for (x, y) in pairs {
            let (rx, ry) = (find(&mut parent, x), find(&mut parent, y));
            if rx != ry {
                parent.insert(rx, ry);
            }
        }
    }
    let keys: Vec<(String, usize)> = parent.keys().cloned().collect();
    keys.into_iter()
        .map(|k| {
            let root = find(&mut parent, k.clone());
            (k, root)
        })
        .collect()
}

/// The segments an agent named, put in order along the edge from the first one, each turned
/// to continue the one before. Segments follow each other where they share a point of the
/// garment (the same corner, or corners a seam joins); failing that, the nearest in 3D.
fn segment_chain(template: &GarmentTemplate, args: &Value) -> Result<Vec<BoundaryRef>, String> {
    let list = args
        .get("segments")
        .and_then(Value::as_array)
        .filter(|l| !l.is_empty())
        .ok_or("segments: [{piece, segment}, …], the first where the collar starts")?;
    let sewn = sewn_points(template);
    let identity = |p: (String, usize)| sewn.get(&p).cloned().unwrap_or(p);
    // Each segment: its reference, its end points as garment points, and in 3D.
    type End = ((String, usize), DVec3);
    let mut segments: Vec<(BoundaryRef, End, End)> = Vec::new();
    for s in list {
        let panel = find_piece(
            template,
            s.get("piece").and_then(Value::as_str).unwrap_or(""),
        )?;
        let edge = s
            .get("segment")
            .and_then(Value::as_str)
            .ok_or("Each segment needs piece and segment")?;
        let (i, a, b) = segment(panel, edge)?;
        let n = panel.polygon.as_ref().map_or(1, |q| q.points.len());
        let world = |q: DVec2| {
            let mut local = DVec3::new(q.x, -q.y, 0.);
            if let Some(wrap) = template.panel_wraps.get(&panel.id) {
                local = wrap.bend(local);
            }
            panel.placement.transform(local)
        };
        segments.push((
            whole(&panel.id, edge, false),
            (identity((panel.id.clone(), i)), world(a)),
            (identity((panel.id.clone(), (i + 1) % n)), world(b)),
        ));
    }
    // How well a segment end continues from a chain end: sharing a garment point beats any
    // distance.
    let gap = |from: &End, to: &End| {
        if from.0 == to.0 {
            -1.
        } else {
            from.1.distance(to.1)
        }
    };
    let mut rest = segments.split_off(1);
    let (mut first, a, b) = segments.remove(0);
    let best = |end: &End, rest: &[(BoundaryRef, End, End)]| {
        rest.iter()
            .map(|(_, x, y)| gap(end, x).min(gap(end, y)))
            .fold(f64::INFINITY, f64::min)
    };
    first.reversed = !rest.is_empty() && best(&a, &rest) < best(&b, &rest);
    let mut end = if first.reversed { a } else { b };
    let mut chain = vec![first];
    while !rest.is_empty() {
        let k = (0..rest.len())
            .min_by(|&i, &j| {
                let d = |k: usize| gap(&end, &rest[k].1).min(gap(&end, &rest[k].2));
                d(i).total_cmp(&d(j))
            })
            .unwrap_or(0);
        let (mut r, x, y) = rest.remove(k);
        r.reversed = gap(&end, &y) < gap(&end, &x);
        end = if r.reversed { x } else { y };
        chain.push(r);
    }
    Ok(chain)
}

fn chain_length(template: &GarmentTemplate, chain: &[BoundaryRef]) -> f64 {
    chain
        .iter()
        .filter_map(|r| {
            let p = template.panels.iter().find(|p| p.id == r.panel)?;
            authoring::edge_length(p.polygon.as_ref()?, r.edge.as_deref()?).ok()
        })
        .sum()
}

fn band_collar(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let chain = segment_chain(template, args)?;
    let height = optional(args, "height_cm").unwrap_or(3.5) / 100.;
    if !(0.01..=0.2).contains(&height) {
        return Err("A band collar is 1 to 20 cm tall".into());
    }
    let length = chain_length(template, &chain);
    let fabric = template
        .panels
        .iter()
        .find(|p| p.id == chain[0].panel)
        .map(|p| p.fabric.clone())
        .unwrap_or_default();
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Collar")
        .to_owned();
    let mut steps = Steps::new(template);
    let collar = add_rectangle(&mut steps, length, height, &fabric)?;
    // The collar's bottom runs right to left; the neckline chain left to right.
    steps.push(Command::SewChain {
        seam: None,
        a: vec![whole(&collar, "edge_3", false)],
        b: chain.clone(),
        reverse: true,
        ease: false,
    })?;
    Ok(Build {
        commands: steps.commands,
        names: vec![(collar.clone(), name)],
        done: format!(
            "Band collar {collar}: {:.1} cm long (the neckline's length) and {:.1} cm tall, \
             sewn along {}; it starts standing on the neckline. Simulate (its answer carries the check)",
            length * 100.,
            height * 100.,
            chain
                .iter()
                .map(|r| format!("{}.{}", r.panel, r.edge.as_deref().unwrap_or("")))
                .collect::<Vec<_>>()
                .join(" + ")
        ),
        history_name: "Band collar",
        lay: Some(Lay::Up {
            piece: collar,
            starts: chain
                .iter()
                .map(|r| {
                    template
                        .panels
                        .iter()
                        .find(|p| p.id == r.panel)
                        .and_then(|p| segment(p, r.edge.as_deref()?).ok())
                        .map_or(DVec2::ZERO, |(_, a, _)| a)
                })
                .collect(),
            chain,
            height,
        }),
    })
}

/// A ruffle: a strip `fullness` times as long as the segments it hangs from (a hem, a
/// neckline), `height_cm` deep, gathered onto them with an eased seam and laid hanging below
/// them already in folds, so it needs no placing.
fn ruffle(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let chain = segment_chain(template, args)?;
    let depth = optional(args, "height_cm").unwrap_or(15.) / 100.;
    if !(0.03..=0.6).contains(&depth) {
        return Err("A ruffle is 3 to 60 cm deep".into());
    }
    let fullness = optional(args, "fullness").unwrap_or(1.6);
    if !(1.0..=3.0).contains(&fullness) {
        return Err("A ruffle's fullness is 1 (flat) to 3 times the hem".into());
    }
    let along = chain_length(template, &chain);
    if along < 0.05 {
        return Err("Those segments are too short for a ruffle".into());
    }
    let length = along * fullness;
    let fabric = template
        .panels
        .iter()
        .find(|p| p.id == chain[0].panel)
        .map(|p| p.fabric.clone())
        .unwrap_or_default();
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Ruffle")
        .to_owned();
    let mut steps = Steps::new(template);
    let strip = add_rectangle(&mut steps, length, depth, &fabric)?;
    // Its top runs left to right, from where the chain starts.
    steps.push(Command::SewChain {
        seam: None,
        a: vec![whole(&strip, "edge_1", false)],
        b: chain.clone(),
        reverse: false,
        ease: fullness > 1.,
    })?;
    let starts = chain
        .iter()
        .map(|r| {
            template
                .panels
                .iter()
                .find(|p| p.id == r.panel)
                .and_then(|p| segment(p, r.edge.as_deref()?).ok())
                .map_or(DVec2::ZERO, |(_, a, _)| a)
        })
        .collect();
    Ok(Build {
        commands: steps.commands,
        names: vec![(strip.clone(), name)],
        done: format!(
            "Ruffle {strip}: {:.1} cm long ({fullness:.1} times the {:.1} cm it hangs from) and \
             {:.1} cm deep, gathered onto {}; it starts hanging below them in folds. Simulate \
             (its answer carries the check)",
            length * 100.,
            along * 100.,
            depth * 100.,
            chain
                .iter()
                .map(|r| format!("{}.{}", r.panel, r.edge.as_deref().unwrap_or("")))
                .collect::<Vec<_>>()
                .join(" + ")
        ),
        history_name: "Ruffle",
        lay: Some(Lay::Down {
            piece: strip,
            chain,
            starts,
            fullness,
            fold: 0.06,
        }),
    })
}

/// The ruffles hanging from the garment, as add_detail makes them: a four-point piece whose
/// edge_1, whole, is gathered (eased) onto segments of other pieces. Ordered to be laid one
/// after another: a ruffle hanging from another ruffle after it. They are found from the
/// seams, so a saved project knows them too.
pub fn hanging_details(template: &GarmentTemplate) -> Vec<Lay> {
    let mut found: Vec<Lay> = Vec::new();
    for seam in &template.seams {
        let a = &seam.a;
        if !seam.allow_ease
            || seam.reverse_b
            || !seam.a_tail.is_empty()
            || a.edge.as_deref() != Some("edge_1")
            || a.range != [0., 1.]
        {
            continue;
        }
        let Some(poly) = template
            .panels
            .iter()
            .find(|p| p.id == a.panel)
            .and_then(|p| p.polygon.as_ref())
        else {
            continue;
        };
        let chain: Vec<BoundaryRef> = std::iter::once(seam.b.clone())
            .chain(seam.b_tail.iter().cloned())
            .collect();
        if poly.points.len() != 4
            || chain
                .iter()
                .any(|r| r.panel == a.panel || r.range != [0., 1.])
        {
            continue;
        }
        let along = chain_length(template, &chain);
        let Ok(length) = authoring::edge_length(poly, "edge_1") else {
            continue;
        };
        if along <= 0. || length < along * 0.99 {
            continue;
        }
        let starts = chain
            .iter()
            .map(|r| {
                template
                    .panels
                    .iter()
                    .find(|p| p.id == r.panel)
                    .and_then(|p| segment(p, r.edge.as_deref()?).ok())
                    .map_or(DVec2::ZERO, |(_, a, _)| a)
            })
            .collect();
        found.push(Lay::Down {
            piece: a.panel.clone(),
            chain,
            starts,
            fullness: length / along,
            fold: 0.06,
        });
    }
    // Hosts first: a ruffle whose chain runs along another ruffle waits for it.
    let mut ordered: Vec<Lay> = Vec::new();
    while !found.is_empty() {
        let pending: Vec<String> = found
            .iter()
            .filter_map(|l| match l {
                Lay::Down { piece, .. } => Some(piece.clone()),
                _ => None,
            })
            .collect();
        let next = found
            .iter()
            .position(|l| match l {
                Lay::Down { chain, .. } => chain.iter().all(|r| !pending.contains(&r.panel)),
                _ => true,
            })
            .unwrap_or(0);
        ordered.push(found.remove(next));
    }
    ordered
}

/// How far a sine wave `fold` long must swing to either side for its path to be `fullness`
/// times as long as the line it follows.
fn fold_amplitude(fullness: f64, fold: f64) -> f64 {
    if fullness <= 1. {
        return 0.;
    }
    let path = |a: f64| {
        let n = 64;
        let k = std::f64::consts::TAU * a / fold;
        (0..n)
            .map(|i| {
                let t = (i as f64 + 0.5) / n as f64 * std::f64::consts::TAU;
                (1. + (k * t.cos()).powi(2)).sqrt()
            })
            .sum::<f64>()
            / n as f64
    };
    let (mut lo, mut hi) = (0., fold * 2.);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.;
        if path(mid) < fullness {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.
}

fn placket(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let host = find_piece(template, text(args, "piece")?)?;
    let edge = text(args, "segment")?;
    let (_, a, b) = segment(host, edge)?;
    let width = optional(args, "width_cm").unwrap_or(3.) / 100.;
    if !(0.01..=0.15).contains(&width) {
        return Err("A placket is 1 to 15 cm wide".into());
    }
    let length = authoring::edge_length(host.polygon.as_ref().ok_or("No outline")?, edge)?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Placket")
        .to_owned();
    let mut steps = Steps::new(template);
    let strip = add_rectangle(&mut steps, length, width, &host.fabric)?;
    steps.push(Command::Sew {
        a: whole(&strip, "edge_1", false),
        b: whole(&host.id, edge, false),
        reverse: false,
        ease: false,
    })?;
    // The strip lies on the piece along the segment, its top edge on it: its x runs along
    // the segment and its y into the piece (a quarter turn on, the outline turning
    // counterclockwise).
    let along = (b - a).normalize_or_zero();
    Ok(Build {
        commands: steps.commands,
        names: vec![(strip.clone(), name)],
        done: format!(
            "Placket {strip}: {:.1} × {:.1} cm, sewn to {}.{edge} and lying on the piece along \
             it. Add buttons with add_buttons; simulate (its answer carries the check)",
            length * 100.,
            width * 100.,
            host.id
        ),
        history_name: "Placket",
        lay: Some(Lay::Over {
            piece: strip,
            host: host.id.clone(),
            offset: a,
            along,
        }),
    })
}

/// Where a material point of a piece starts in 3D: its placement, after its wrap.
fn arranged(template: &GarmentTemplate, panel: &str, q: DVec2) -> Option<DVec3> {
    let p = template.panels.iter().find(|p| p.id == panel)?;
    let mut local = DVec3::new(q.x, -q.y, 0.);
    if let Some(wrap) = template.panel_wraps.get(panel) {
        local = wrap.bend(local);
    }
    Some(p.placement.transform(local))
}

/// Where a chain of segments starts and ends in 3D, each segment in its chain direction.
fn chain_ends(template: &GarmentTemplate, chain: &[BoundaryRef]) -> Option<[DVec3; 2]> {
    let ends = |r: &BoundaryRef| -> Option<[DVec3; 2]> {
        let panel = template.panels.iter().find(|p| p.id == r.panel)?;
        let (_, a, b) = segment(panel, r.edge.as_deref()?).ok()?;
        let (a, b) = if r.reversed { (b, a) } else { (a, b) };
        Some([
            arranged(template, &r.panel, a)?,
            arranged(template, &r.panel, b)?,
        ])
    };
    Some([ends(chain.first()?)?[0], ends(chain.last()?)?[1]])
}

/// Whether side b must run the other way for its ends to meet side a's nearer ends.
fn crossed(template: &GarmentTemplate, a: &[BoundaryRef], b: &[BoundaryRef]) -> bool {
    match (chain_ends(template, a), chain_ends(template, b)) {
        (Some([a0, a1]), Some([b0, b1])) => {
            a0.distance(b0) + a1.distance(b1) > a0.distance(b1) + a1.distance(b0)
        }
        _ => false,
    }
}

fn names(list: Option<&Value>, what: &str) -> Result<Vec<String>, String> {
    let list = list
        .and_then(Value::as_array)
        .filter(|l| !l.is_empty())
        .ok_or_else(|| format!("'{what}' is missing"))?;
    list.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("'{what}' lists segment names"))
        })
        .collect()
}

/// A sleeve set into its armhole, as draft_garment's shirt does it: wrapped round the avatar's
/// arm just below the shoulder (clear of `body`), its cap sewn to the front and back armholes
/// with ease (gathered when much longer: a puffed sleeve) and its underarm seam closed. Seams
/// already on those segments are replaced. `arms` are the avatar's shoulder and elbow joints,
/// the +x arm (the avatar's left) first.
pub fn set_sleeve(
    template: &GarmentTemplate,
    args: &Value,
    arms: [[DVec3; 2]; 2],
    body: Option<&[DVec3]>,
) -> Result<Build, String> {
    let sleeve = find_piece(template, text(args, "sleeve")?)?;
    let polygon = sleeve
        .polygon
        .as_ref()
        .ok_or("The sleeve has no editable outline")?;
    let k = match text(args, "side")? {
        "left" => 0,
        "right" => 1,
        other => return Err(format!("side '{other}': the avatar's left or right")),
    };
    let cap = names(args.get("cap"), "cap")?;
    let underarm = match args.get("underarm") {
        None | Some(Value::Null) => None,
        Some(v) => Some(names(Some(v), "underarm")?),
    };
    if underarm.as_ref().is_some_and(|u| u.len() != 2) {
        return Err("underarm names the sleeve's two side segments".into());
    }
    for name in cap.iter().chain(underarm.iter().flatten()) {
        segment(sleeve, name)?;
    }
    let ease = args.get("ease").and_then(Value::as_bool).unwrap_or(true);
    let (lo, hi) = polygon.points.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let size = hi - lo;
    // On the arm: placement and wrap for an outline from (0, 0), moved to where this one lies.
    let (mut placement, mut wrap) =
        crate::garment::presets::sleeve_on_arm(arms[k], k == 0, size.x, size.y, body)?;
    placement.translation -= placement.rotation() * DVec3::new(lo.x, -lo.y, 0.);
    wrap.axis_x_m += lo.x;

    let mut steps = Steps::new(template);
    // Seams already on the sleeve's cap and underarm, or on the armholes, give way.
    let armhole_args = json!({"segments": args.get("armhole").cloned().unwrap_or(Value::Null)});
    let armhole_refs: Vec<(String, String)> = args
        .get("armhole")
        .and_then(Value::as_array)
        .filter(|l| !l.is_empty())
        .ok_or("'armhole' is missing: [{piece, segment}, …] the bodice's armhole on that side")?
        .iter()
        .map(|s| {
            let piece = find_piece(
                template,
                s.get("piece").and_then(Value::as_str).unwrap_or(""),
            )?;
            let edge = s.get("segment").and_then(Value::as_str).unwrap_or("");
            segment(piece, edge)?;
            Ok((piece.id.clone(), edge.to_owned()))
        })
        .collect::<Result<_, String>>()?;
    let replaced: Vec<String> = template
        .seams
        .iter()
        .filter(|s| {
            s.references().any(|r| {
                let edge = r.edge.as_deref().unwrap_or("");
                (r.panel == sleeve.id
                    && (cap.iter().any(|c| c == edge)
                        || underarm.iter().flatten().any(|u| u == edge)))
                    || armhole_refs.iter().any(|(p, e)| *p == r.panel && e == edge)
            })
        })
        .map(|s| s.id.clone())
        .collect();
    if !replaced.is_empty() {
        steps.push(Command::RemoveSeams {
            seams: replaced.clone(),
        })?;
    }
    steps.push(Command::Arrange {
        panel: sleeve.id.clone(),
        placement,
        wrap: Some(wrap),
    })?;
    let placed = steps.template.clone();
    let cap_args = json!({"segments": cap.iter().map(|c| json!({"piece": sleeve.id, "segment": c})).collect::<Vec<_>>()});
    let cap_chain = segment_chain(&placed, &cap_args)?;
    let hole_chain = segment_chain(&placed, &armhole_args)?;
    let mut sewn = Vec::new();
    if cap_chain.len() == 2 && hole_chain.len() == 2 {
        // Each cap half to the armhole it faces, so the cap's top meets the shoulder.
        let middle = |r: &BoundaryRef| {
            chain_ends(&placed, std::slice::from_ref(r)).map(|[a, b]| (a + b) / 2.)
        };
        let straight = match (
            middle(&cap_chain[0]),
            middle(&cap_chain[1]),
            middle(&hole_chain[0]),
            middle(&hole_chain[1]),
        ) {
            (Some(c0), Some(c1), Some(h0), Some(h1)) => {
                c0.distance(h0) + c1.distance(h1) <= c0.distance(h1) + c1.distance(h0)
            }
            _ => true,
        };
        let pairs = if straight {
            [(0, 0), (1, 1)]
        } else {
            [(0, 1), (1, 0)]
        };
        // The cap's top meets the armhole's shoulder end. Pieces are drawn upright (y down the
        // body), so each is the segment's higher end on the board: exact, unlike distances
        // between pieces that still start apart.
        let higher_first = |r: &BoundaryRef| -> Option<bool> {
            let panel = placed.panels.iter().find(|p| p.id == r.panel)?;
            let (_, a, b) = segment(panel, r.edge.as_deref()?).ok()?;
            Some(a.y < b.y)
        };
        for (c, h) in pairs {
            let (a, b) = (cap_chain[c].clone(), hole_chain[h].clone());
            let reverse = match (higher_first(&a), higher_first(&b)) {
                (Some(t), Some(s)) => t != s,
                _ => crossed(&placed, std::slice::from_ref(&a), std::slice::from_ref(&b)),
            };
            sewn.push(format!(
                "{}.{} ↔ {}.{}",
                a.panel,
                a.edge.clone().unwrap_or_default(),
                b.panel,
                b.edge.clone().unwrap_or_default()
            ));
            steps.push(Command::Sew {
                a: BoundaryRef {
                    reversed: false,
                    ..a
                },
                b: BoundaryRef {
                    reversed: false,
                    ..b
                },
                reverse,
                ease,
            })?;
        }
    } else {
        let reverse = crossed(&placed, &cap_chain, &hole_chain);
        sewn.push(format!(
            "cap ({}) ↔ armhole ({})",
            cap.join(" + "),
            armhole_refs
                .iter()
                .map(|(p, e)| format!("{p}.{e}"))
                .collect::<Vec<_>>()
                .join(" + ")
        ));
        steps.push(Command::SewChain {
            seam: None,
            a: cap_chain,
            b: hole_chain,
            reverse,
            ease,
        })?;
    }
    if let Some([u0, u1]) = underarm.as_deref() {
        // Their ends at the cap (the top of the outline) meet.
        let top_first = |name: &str| -> Result<bool, String> {
            let (_, a, b) = segment(sleeve, name)?;
            Ok(a.y <= b.y)
        };
        let reverse = top_first(u0)? != top_first(u1)?;
        sewn.push(format!("underarm {u0} ↔ {u1}"));
        steps.push(Command::Sew {
            a: whole(&sleeve.id, u0, false),
            b: whole(&sleeve.id, u1, false),
            reverse,
            ease: false,
        })?;
    }
    Ok(Build {
        commands: steps.commands,
        names: vec![],
        done: format!(
            "Sleeve {} set into the {} armhole: {}{}. It starts wrapped round the arm below the \
             shoulder. Simulate (its answer carries the check)",
            sleeve.id,
            if k == 0 { "left" } else { "right" },
            sewn.join("; "),
            if replaced.is_empty() {
                String::new()
            } else {
                format!(" (replacing seams {})", replaced.join(", "))
            }
        ),
        history_name: "Set sleeve",
        lay: None,
    })
}

/// A piece's box on the board: its layout origin and its size (turns ignored).
fn board_box(template: &GarmentTemplate, i: usize) -> (DVec2, DVec2) {
    let lo = authoring::layout(template, i);
    (lo, lo + crate::agent_ops::piece_size(&template.panels[i]))
}

/// Pieces `ids` that overlap another piece on the board move to free space, to the right of
/// every piece: new pieces from a cut, a copy or a merge, or a drafted garment's pieces, so
/// none lies on top of another. Board only; the cloth is not touched.
pub fn spread_on_board(template: &mut GarmentTemplate, ids: &[String]) {
    let overlaps = |a: (DVec2, DVec2), b: (DVec2, DVec2)| {
        let gap = 0.005;
        a.0.x + gap < b.1.x && b.0.x + gap < a.1.x && a.0.y + gap < b.1.y && b.0.y + gap < a.1.y
    };
    for id in ids {
        let Some(i) = template.panels.iter().position(|p| &p.id == id) else {
            continue;
        };
        let mine = board_box(template, i);
        let crowded =
            (0..template.panels.len()).any(|j| j != i && overlaps(mine, board_box(template, j)));
        if crowded {
            // Freeze every implicit layout first: moving one must not move the others.
            for k in 0..template.panels.len() {
                let at = authoring::layout(template, k);
                template.panels[k].layout_2d.get_or_insert(at);
            }
            let others = {
                let mut t = template.clone();
                t.panels.remove(i);
                t
            };
            template.panels[i].layout_2d = Some(crate::agent_ops::free_board_spot(&others));
        }
    }
}

/// Names for pieces an edit made (a cut, a copy, a merge) that would share a name with
/// another piece: a half of a cut piece is named for where it lies on the board against the
/// other half ("Front (upper)" and "Front (lower)", or left and right); anything else still
/// shared gets a number. Agents should then rename pieces for what they are.
pub fn name_new_pieces(before: &GarmentTemplate, after: &mut GarmentTemplate) {
    let base = |name: &str| -> String {
        let name = name.trim();
        match name.rsplit_once(' ') {
            Some((head, tail)) if tail.chars().all(|c| c.is_ascii_digit()) => head.to_owned(),
            _ => name.to_owned(),
        }
    };
    let new: Vec<usize> = (0..after.panels.len())
        .filter(|&i| !before.panels.iter().any(|p| p.id == after.panels[i].id))
        .collect();
    for &i in &new {
        let stem = base(&after.panels[i].name);
        // The piece it was cut from: an old piece of the same name whose outline changed.
        let sibling = (0..after.panels.len()).find(|&j| {
            j != i
                && base(&after.panels[j].name) == stem
                && before.panels.iter().any(|p| {
                    p.id == after.panels[j].id
                        && serde_json::to_value(&p.polygon).ok()
                            != serde_json::to_value(&after.panels[j].polygon).ok()
                })
        });
        if let Some(j) = sibling {
            let centre = |k: usize| {
                let (lo, hi) = board_box(after, k);
                (lo + hi) / 2.
            };
            let d = centre(i) - centre(j);
            // y runs down the board.
            let (mine, theirs) = if d.y.abs() >= d.x.abs() {
                if d.y > 0. {
                    ("lower", "upper")
                } else {
                    ("upper", "lower")
                }
            } else if d.x > 0. {
                ("right", "left")
            } else {
                ("left", "right")
            };
            after.panels[i].name = format!("{stem} ({mine})");
            if base(&after.panels[j].name) == after.panels[j].name.trim()
                || after.panels[j].name.trim() != stem
            {
                after.panels[j].name = format!("{stem} ({theirs})");
            }
        }
    }
    // Whatever is still shared gets a number.
    for &i in &new {
        let taken = |name: &str, panels: &[crate::garment::template::Panel]| {
            panels
                .iter()
                .enumerate()
                .any(|(k, p)| k != i && p.name.trim() == name)
        };
        if taken(after.panels[i].name.trim(), &after.panels) {
            let stem = base(&after.panels[i].name);
            let name = (2..)
                .map(|n| format!("{stem} {n}"))
                .find(|n| !taken(n, &after.panels))
                .unwrap_or_default();
            after.panels[i].name = name;
        }
    }
}

/// Each segment of a chain on the drape, in chain order: its cloth points and its length at
/// rest (along the material).
fn chain_runs(
    garment: &CompiledGarment,
    x: &[DVec3],
    chain: &[BoundaryRef],
    starts: &[DVec2],
) -> Vec<(Vec<DVec3>, f64)> {
    let uv = &garment.mesh.uv;
    chain
        .iter()
        .zip(starts)
        .filter_map(|(r, start)| {
            let range = garment.panels.iter().find(|p| p.id == r.panel)?;
            let mut run = range.boundaries.get(r.edge.as_ref()?)?.clone();
            // The compiled boundary may run either way: first its segment's own direction,
            // then the chain's.
            if run.len() > 1
                && uv[run[run.len() - 1]].distance(*start) < uv[run[0]].distance(*start)
            {
                run.reverse();
            }
            if r.reversed {
                run.reverse();
            }
            let rest = run.windows(2).map(|w| uv[w[0]].distance(uv[w[1]])).sum();
            Some((run.iter().map(|v| x[*v]).collect(), rest))
        })
        .collect()
}

/// The point at share `t` (0 to 1) of a polyline's length.
fn at_share(points: &[DVec3], t: f64) -> DVec3 {
    let total: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut left = t.clamp(0., 1.) * total;
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if left <= d {
            return if d > 0. {
                w[0].lerp(w[1], left / d)
            } else {
                w[0]
            };
        }
        left -= d;
    }
    points.last().copied().unwrap_or(DVec3::ZERO)
}

/// The point of a chain at `s` metres of rest length from its start.
fn on_chain(runs: &[(Vec<DVec3>, f64)], s: f64) -> DVec3 {
    let mut left = s.max(0.);
    for (k, (run, rest)) in runs.iter().enumerate() {
        if left <= *rest || k + 1 == runs.len() {
            return at_share(run, if *rest > 0. { left / rest } else { 0. });
        }
        left -= rest;
    }
    DVec3::ZERO
}

/// Where each point of the new piece starts, on the drape as it is: `(vertex, position)`.
/// `clearance` keeps it off the cloth it lies on; `axis` is a point on the body's vertical
/// axis, so "outward" means away from it.
pub fn lay(
    garment: &CompiledGarment,
    x: &[DVec3],
    lay: &Lay,
    clearance: f64,
    axis: DVec3,
) -> Vec<(usize, DVec3)> {
    lay_with_collider(garment, x, lay, clearance, axis, None)
}

/// [`lay`] with access to the avatar's [`crate::avatar::MeshCollider`] for collider-aware
/// collar frustums (`Lay::Up`) and surface-projected overlays (`Lay::Over`).
pub fn lay_with_collider(
    garment: &CompiledGarment,
    x: &[DVec3],
    lay: &Lay,
    clearance: f64,
    axis: DVec3,
    collider: Option<&crate::avatar::MeshCollider>,
) -> Vec<(usize, DVec3)> {
    match lay {
        Lay::Over {
            piece,
            host,
            offset,
            along,
        } => crate::garment::sdf_arrange::lay_over(
            garment, x, piece, host, *offset, *along, clearance, axis, collider,
        ),
        Lay::Up {
            piece,
            chain,
            starts,
            height,
        } => crate::garment::sdf_arrange::lay_up(
            garment, x, piece, chain, starts, *height, clearance, axis, collider,
        ),
        Lay::Down {
            piece,
            chain,
            starts,
            fullness,
            fold,
        } => {
            let Some(range) = garment.panels.iter().find(|p| &p.id == piece) else {
                return vec![];
            };
            let vertices: Vec<usize> = range.vertices.clone().collect();
            let runs = chain_runs(garment, x, chain, starts);
            let total: f64 = runs.iter().map(|(_, r)| r).sum();
            let margin = (2. * clearance).min(total * 0.02);
            let length = vertices
                .iter()
                .map(|v| garment.mesh.uv[*v].x)
                .fold(0f64, f64::max)
                .max(1e-9);
            // The strip follows the chain shortened by its fullness, swinging outward in folds
            // that take up the rest of its length; never inside the line it hangs from.
            let amplitude = fold_amplitude(*fullness, *fold);
            vertices
                .iter()
                .map(|v| {
                    let uv = garment.mesh.uv[*v];
                    let s = margin + uv.x / length * (total - 2. * margin);
                    let p = on_chain(&runs, s);
                    let mut out = p - axis;
                    out.y = 0.;
                    let out = out.normalize_or_zero();
                    let swing = amplitude * (1. + (std::f64::consts::TAU * s / fold).sin());
                    (*v, p - DVec3::Y * uv.y + out * (clearance + swing))
                })
                .collect()
        }
    }
}

// ---------------------------------------------------------------------------------------
// Trims, graphics and props: zippers, stripes, topstitching, prints and rigid 3D objects.
// ---------------------------------------------------------------------------------------

/// The kinds of trim `add_trim` lays.
pub const TRIM_KINDS: [&str; 4] = ["zipper", "piping", "topstitch", "fray"];

/// Named places on a piece: shares of its bounding box as the piece is drawn on the board
/// (x right, y down), so "upper" is the smaller y.
pub const ANCHORS: [(&str, f64, f64); 7] = [
    ("centre", 0.5, 0.5),
    ("upper_left", 0.25, 0.25),
    ("upper_centre", 0.5, 0.25),
    ("upper_right", 0.75, 0.25),
    ("lower_left", 0.25, 0.75),
    ("lower_centre", 0.5, 0.75),
    ("lower_right", 0.75, 0.75),
];

/// The picture files `place_graphic` reads from disk.
pub const GRAPHIC_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// The 3D files `attach_prop_3d` reads from disk: the ones File › Open › Trim offers.
pub const PROP_EXTENSIONS: [&str; 12] = [
    "obj", "gltf", "glb", "vrm", "stl", "ply", "dae", "fbx", "abc", "usda", "usd", "usdz",
];

/// A mesh in metres: vertices and triangles.
type Solid = (Vec<[f32; 3]>, Vec<[u32; 3]>);

/// A built-in prop: its default label, vertices and triangles.
pub type PropShape = (&'static str, Vec<[f32; 3]>, Vec<[u32; 3]>);

/// The built-in shapes of `attach_prop_3d`.
pub const PROP_PRIMITIVES: [&str; 6] = [
    "box",
    "screen_bezel",
    "speaker_cone",
    "disc",
    "stud",
    "dome",
];

/// Side of the square picture a swatch is drawn in, pixels.
pub const SWATCH_PX: u32 = 256;

/// An argument that is there and not null.
fn given<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    args.get(key).filter(|v| !v.is_null())
}

/// A number argument within `lo..=hi`, or `default` when it is left out.
fn bounded(args: &Value, key: &str, default: f64, lo: f64, hi: f64) -> Result<f64, String> {
    match given(args, key) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite() && (lo..=hi).contains(x))
            .ok_or_else(|| format!("'{key}' is a number from {lo} to {hi}")),
    }
}

/// A whole-number argument within `lo..=hi`, or `default` when it is left out.
fn integer(args: &Value, key: &str, default: u64, lo: u64, hi: u64) -> Result<u64, String> {
    match given(args, key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| (lo..=hi).contains(n))
            .ok_or_else(|| format!("'{key}' is a whole number from {lo} to {hi}")),
    }
}

/// A text argument, trimmed, when it is there.
fn word<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    given(args, key)
        .map(|v| {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("'{key}' is text"))
        })
        .transpose()
}

/// The outline of a piece in material metres.
fn outline(panel: &Panel) -> Result<&[DVec2], String> {
    panel
        .polygon
        .as_ref()
        .map(|p| p.points.as_slice())
        .filter(|p| p.len() >= 3)
        .ok_or_else(|| format!("Piece '{}' has no editable outline", panel.id))
}

fn bounding_box(points: &[DVec2]) -> (DVec2, DVec2) {
    points.iter().fold(
        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    )
}

fn path_length(path: &[DVec2]) -> f64 {
    path.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// The first `prefix_N` not in use.
fn unused_id(prefix: &str, used: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| format!("{prefix}_{n}"))
        .find(|id| !used(id))
        .unwrap_or_default()
}

/// A named place ([`ANCHORS`]) on a piece, in material metres: the share of the bounding box,
/// drawn in towards the middle when that falls outside a piece that is not a rectangle.
pub fn anchor_point(points: &[DVec2], name: &str) -> Result<DVec2, String> {
    let key = name.trim().to_ascii_lowercase().replace("center", "centre");
    let &(_, fx, fy) = ANCHORS.iter().find(|(n, ..)| *n == key).ok_or_else(|| {
        let names: Vec<&str> = ANCHORS.iter().map(|(n, ..)| *n).collect();
        format!("anchor '{name}': {}", names.join(", "))
    })?;
    let (lo, hi) = bounding_box(points);
    let size = hi - lo;
    let wanted = lo + DVec2::new(fx, fy) * size;
    if inside(points, wanted) {
        return Ok(wanted);
    }
    let middle = lo + size / 2.;
    let mut reach = 0.;
    if inside(points, middle) {
        // The farthest point towards `wanted` that is still on the piece, with some margin.
        let (mut good, mut bad) = (0., 1.);
        for _ in 0..30 {
            let t = 0.5 * (good + bad);
            if inside(points, middle.lerp(wanted, t)) {
                good = t;
            } else {
                bad = t;
            }
        }
        reach = good * 0.8;
    }
    let found = middle.lerp(wanted, reach);
    if inside(points, found) {
        Ok(found)
    } else {
        Err(format!(
            "The {key} of this piece is not on the cloth: give at_cm instead"
        ))
    }
}

/// Where something goes on a piece, as `at_cm` or `anchor` (the middle by default), checked to
/// be on the piece: the point in material metres and how to say it.
fn spot(panel: &Panel, args: &Value) -> Result<(DVec2, String), String> {
    let points = outline(panel)?;
    let say = |p: DVec2| format!("[{:.1}, {:.1}] cm", p.x * 100., p.y * 100.);
    match (given(args, "at_cm"), given(args, "anchor")) {
        (Some(_), Some(_)) => Err("Give at_cm or anchor, not both".into()),
        (Some(v), None) => {
            let p =
                pair(v).ok_or("at_cm: [x, y] in cm on the piece (piece_detail's coordinates)")?;
            if !inside(points, p) {
                return Err(format!(
                    "at_cm {} is outside {}: piece_detail has its outline",
                    say(p),
                    panel.id
                ));
            }
            Ok((p, format!("at {}", say(p))))
        }
        (None, anchor) => {
            let name = anchor
                .map(|v| v.as_str().ok_or("anchor is a name such as upper_left"))
                .transpose()?
                .unwrap_or("centre");
            let p = anchor_point(points, name)?;
            Ok((p, format!("at its {name} ({})", say(p))))
        }
    }
}

/// How an `add_trim` looks, with the sizes in metres.
enum Look {
    Zipper { width: f64 },
    Piping { diameter: f64 },
    Topstitch { rows: u8, spacing: f64 },
    Fray { length: f64, density: f64 },
}

impl Look {
    /// How far inside an edge a trim of this look runs by default, metres: the cloth edge
    /// stays clear of it (a zipper tape's edge on the seam line, a cord and stitched rows
    /// wholly inside), and not closer than the meshed edge reliably reaches.
    fn default_inset(&self) -> f64 {
        match self {
            Look::Zipper { width } => (0.5 * width).max(0.006),
            Look::Piping { diameter } => (0.5 * diameter + 0.002).max(0.004),
            Look::Topstitch { rows, spacing } => {
                (0.5 * (f64::from(*rows) - 1.) * spacing + 0.002).max(0.004)
            }
            Look::Fray { .. } => trims::FRAY_INSET_M,
        }
    }

    fn kind(&self, path_m: Vec<DVec2>) -> TrimKind {
        match *self {
            Look::Zipper { width } => TrimKind::Zipper {
                path_m,
                width_m: width,
            },
            Look::Piping { diameter } => TrimKind::Piping {
                path_m,
                diameter_m: diameter,
            },
            Look::Topstitch { rows, spacing } => TrimKind::Topstitch {
                path_m,
                rows,
                spacing_m: spacing,
            },
            Look::Fray { length, density } => TrimKind::Fray {
                path_m,
                length_m: length,
                density_per_m: density,
            },
        }
    }
}

/// A zipper, piping, topstitching or a frayed edge along a segment of a piece (set slightly
/// inside its edge, `count` parallel runs `spacing_cm` apart: sport stripes) or along an
/// explicit `path_cm` inside the piece. Every run is one trim; all are one undo step.
pub fn add_trim(template: &GarmentTemplate, args: &Value) -> Result<Build, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let name = text(args, "kind")?.to_ascii_lowercase();
    let look = match name.as_str() {
        "zipper" => Look::Zipper {
            width: bounded(args, "width_cm", 1.2, 0.3, 5.)? / 100.,
        },
        "piping" => Look::Piping {
            diameter: bounded(args, "diameter_cm", 0.4, 0.1, 3.)? / 100.,
        },
        "topstitch" => Look::Topstitch {
            rows: integer(args, "rows", 1, 1, 8)? as u8,
            spacing: bounded(args, "row_spacing_cm", 0.3, 0.05, 2.)? / 100.,
        },
        "fray" => Look::Fray {
            length: bounded(args, "length_cm", 1.2, 0.2, 5.)? / 100.,
            density: bounded(args, "density_per_m", 400., 20., 2000.)?,
        },
        other => return Err(format!("kind '{other}': {}", TRIM_KINDS.join(", "))),
    };
    let points = outline(panel)?;
    let (paths, place) = match (word(args, "segment")?, given(args, "path_cm")) {
        (Some(_), Some(_)) => return Err("Give a segment or path_cm, not both".into()),
        (None, None) => {
            return Err("Say where: a segment of the piece, or path_cm [[x, y], …] in cm".into());
        }
        (Some(edge), None) => {
            segment(panel, edge)?;
            let polygon = panel
                .polygon
                .as_ref()
                .ok_or_else(|| format!("Piece '{}' has no editable outline", panel.id))?;
            let count = integer(args, "count", 1, 1, 8)? as usize;
            let offset = bounded(args, "offset_cm", look.default_inset() * 100., 0.2, 50.)? / 100.;
            let spacing = bounded(args, "spacing_cm", 1., 0.2, 50.)? / 100.;
            let mut paths = Vec::new();
            for k in 0..count {
                let d = offset + k as f64 * spacing;
                let path = lines2d::offset_lines_with_inset(
                    polygon,
                    edge,
                    1,
                    d,
                    false,
                    false,
                    lines2d::OUTLINE_GAP_M,
                )
                .map_err(|e| e.to_string())
                .and_then(|mut lines| lines.pop().ok_or_else(|| "no line".to_owned()))
                .map_err(|e| {
                    format!(
                        "{} cm inside {}.{edge} there is no room for the {} ({e}): use a \
                             smaller offset_cm or spacing_cm",
                        cm(d),
                        panel.id,
                        name
                    )
                })?;
                paths.push(path);
            }
            let plural = if count == 1 { "" } else { "s" };
            (
                paths,
                format!(
                    "along {}.{edge}, {:.1} cm inside it ({count} run{plural})",
                    panel.id,
                    offset * 100.
                ),
            )
        }
        (None, Some(v)) => {
            for key in ["offset_cm", "count", "spacing_cm"] {
                if given(args, key).is_some() {
                    return Err(format!("{key} goes with a segment, not with path_cm"));
                }
            }
            let path: Vec<DVec2> = v
                .as_array()
                .ok_or("path_cm: [[x, y], …] in cm")?
                .iter()
                .map(|p| pair(p).ok_or("Each point of path_cm is [x, y] in cm"))
                .collect::<Result<_, _>>()?;
            if !(2..=64).contains(&path.len()) {
                return Err("path_cm has 2 to 64 points".into());
            }
            let on_piece = |p: DVec2| inside(points, p);
            for (k, p) in path.iter().enumerate() {
                if !on_piece(*p) {
                    return Err(format!(
                        "Point {} of path_cm ([{:.1}, {:.1}] cm) is outside {}: piece_detail has \
                         its outline",
                        k + 1,
                        p.x * 100.,
                        p.y * 100.,
                        panel.id
                    ));
                }
            }
            if path.windows(2).any(|w| !on_piece(0.5 * (w[0] + w[1]))) {
                return Err(format!(
                    "path_cm leaves {} between its points: add points that follow the piece",
                    panel.id
                ));
            }
            let at = format!("along a path of {} points", path.len());
            (vec![path], at)
        }
    };
    if let Look::Fray { density, .. } = look {
        let threads = paths.iter().map(|p| path_length(p)).sum::<f64>() * density;
        if threads > trims::MAX_FRAY_THREADS as f64 {
            return Err(format!(
                "That fray would draw about {threads:.0} threads (at most {}): lower \
                 density_per_m or fray a shorter edge",
                trims::MAX_FRAY_THREADS
            ));
        }
    }
    let mut steps = Steps::new(template);
    let mut ids = Vec::new();
    for path_m in paths {
        let id = unused_id("trim", |id| steps.template.trims.iter().any(|t| t.id == id));
        let trim = Trim {
            id: id.clone(),
            panel_id: panel.id.clone(),
            kind: look.kind(path_m),
        };
        trim.validate()
            .map_err(|e| format!("The {name} cannot be made: {e}. Check its sizes and path"))?;
        steps.push(Command::SetTrim { trim })?;
        ids.push(id);
    }
    let (history_name, note) = match look {
        Look::Zipper { .. } => (
            "Zipper",
            "drawn tape and teeth on the cloth's front face: the look, not the drape (a zipper \
             that closes a seam is edit SetSeamZipper)",
        ),
        Look::Piping { .. } => (
            "Piping",
            "a cord drawn on the cloth's front face: the look, not the drape",
        ),
        Look::Topstitch { .. } => (
            "Topstitching",
            "stitching drawn on the cloth's front face: the look, not the drape",
        ),
        Look::Fray { .. } => (
            "Fray edge",
            "loose threads drawn in the 3D view only: not simulated, not exported",
        ),
    };
    Ok(Build {
        done: format!(
            "{} {name} trim(s) {place} on {} ({}): {note}. Undo takes them all back at once",
            ids.len(),
            panel.id,
            ids.join(", ")
        ),
        commands: steps.commands,
        names: vec![],
        history_name,
        lay: None,
    })
}

/// Where a picture for `place_graphic` comes from; exactly one is named.
#[derive(Clone, Debug, PartialEq)]
pub enum ImageSource {
    /// The name of an attached image.
    Attachment(String),
    /// A plain file name in Documents/FashionCraft.
    File(String),
    /// A flat colour shape made for the job.
    Swatch { rgb: [u8; 3], circle: bool },
}

/// A file name an agent gave for a file in Documents/FashionCraft: a plain name (no folders,
/// no `..`) with one of `extensions`.
pub fn staged_file_name(name: &str, extensions: &[&str]) -> Result<String, String> {
    let name = crate::agent::plain_name(name)?;
    if name.contains("..") {
        return Err(format!("'{name}' is not a plain file name"));
    }
    if !has_extension(std::path::Path::new(&name), extensions) {
        return Err(format!("'{name}' must be a {} file", extensions.join(", ")));
    }
    Ok(name)
}

/// Whether `path` ends in one of `extensions` (any case).
pub fn has_extension(path: &std::path::Path, extensions: &[&str]) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| extensions.contains(&e.as_str()))
}

/// `swatch_rgb` and `shape`, when a flat colour was asked for.
fn swatch_request(args: &Value) -> Result<Option<([u8; 3], bool)>, String> {
    let Some(v) = given(args, "swatch_rgb") else {
        if given(args, "shape").is_some() {
            return Err("shape goes with swatch_rgb".into());
        }
        return Ok(None);
    };
    let channels = v
        .as_array()
        .filter(|a| a.len() == 3)
        .and_then(|a| {
            a.iter()
                .map(|c| {
                    c.as_f64()
                        .filter(|f| f.fract() == 0. && (0. ..=255.).contains(f))
                        .map(|f| f as u8)
                })
                .collect::<Option<Vec<u8>>>()
        })
        .ok_or("swatch_rgb is [r, g, b], each a whole number from 0 to 255")?;
    let circle = match word(args, "shape")?.unwrap_or("rect") {
        "rect" => false,
        "circle" => true,
        other => return Err(format!("shape '{other}': rect or circle")),
    };
    Ok(Some(([channels[0], channels[1], channels[2]], circle)))
}

/// The picture `place_graphic` was asked for: an attachment, a file or a swatch, one of them.
pub fn image_source(args: &Value) -> Result<ImageSource, String> {
    let attachment = word(args, "attachment")?;
    let file = word(args, "file")?;
    match (attachment, file, swatch_request(args)?) {
        (Some(a), None, None) => Ok(ImageSource::Attachment(a.to_owned())),
        (None, Some(f), None) => Ok(ImageSource::File(staged_file_name(f, &GRAPHIC_EXTENSIONS)?)),
        (None, None, Some((rgb, circle))) => Ok(ImageSource::Swatch { rgb, circle }),
        (None, None, None) => Err(
            "Give the picture: an attachment (an attached image), a file \
             (in Documents/FashionCraft) or swatch_rgb [r, g, b]"
                .into(),
        ),
        _ => Err("Give only one of attachment, file and swatch_rgb".into()),
    }
}

/// The file a swatch is staged in, in Documents/FashionCraft: the same colour and shape
/// always give the same file.
pub fn swatch_name(rgb: [u8; 3], circle: bool) -> String {
    format!(
        "swatch-{:02x}{:02x}{:02x}-{}.png",
        rgb[0],
        rgb[1],
        rgb[2],
        if circle { "circle" } else { "rect" }
    )
}

/// A flat colour as a [`SWATCH_PX`] square PNG: all of it, or a circle with a soft edge on
/// transparent ground.
pub fn swatch_png(rgb: [u8; 3], circle: bool) -> Result<Vec<u8>, String> {
    let mut image = image::RgbaImage::new(SWATCH_PX, SWATCH_PX);
    let middle = f64::from(SWATCH_PX) / 2.;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let alpha = if circle {
            let d = (f64::from(x) + 0.5 - middle).hypot(f64::from(y) + 0.5 - middle);
            ((middle - 1. - d + 0.5).clamp(0., 1.) * 255.).round() as u8
        } else {
            255
        };
        *pixel = image::Rgba([rgb[0], rgb[1], rgb[2], alpha]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("Could not make the swatch: {e}"))?;
    Ok(out)
}

/// The file a pasted picture is staged in: its name and a hash of its pixels, so two pictures
/// pasted under one name stay two files.
pub fn staged_png_name(label: &str, png: &[u8]) -> String {
    let stem = label.rsplit_once('.').map_or(label, |(s, _)| s);
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    // FNV-1a: a name, not a security measure.
    let hash = png.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!(
        "{}-{:08x}.png",
        if stem.is_empty() { "image" } else { &stem },
        hash as u32
    )
}

/// A print, patch or badge on a piece: `width_cm` wide (12 by default), as tall as the picture
/// (`size_px`) says unless `height_cm` is given, centred at `at_cm` or an `anchor`, turned
/// `rotation_degrees`, on the `side` of the cloth, `opacity` 0 to 1. The picture itself is
/// `asset_id` in the project; this checks and places it, and loads nothing.
pub fn place_graphic(
    template: &GarmentTemplate,
    args: &Value,
    asset_id: &str,
    size_px: (u32, u32),
) -> Result<Build, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let (centre, place) = spot(panel, args)?;
    if size_px.0 == 0 || size_px.1 == 0 {
        return Err("The picture has no size".into());
    }
    let width = bounded(args, "width_cm", 12., 0.5, 200.)? / 100.;
    let height = match given(args, "height_cm") {
        Some(_) => bounded(args, "height_cm", 0., 0.5, 200.)? / 100.,
        None => width * f64::from(size_px.1) / f64::from(size_px.0),
    };
    let rotation = bounded(args, "rotation_degrees", 0., -3600., 3600.)?;
    let opacity = bounded(args, "opacity", 1., 0., 1.)?;
    let side = match word(args, "side")?.unwrap_or("front") {
        "front" => GraphicSide::Front,
        "back" => GraphicSide::Back,
        other => return Err(format!("side '{other}': front or back")),
    };
    let placement = GraphicPlacement {
        id: unused_id("graphic", |id| template.graphics.iter().any(|g| g.id == id)),
        panel_id: panel.id.clone(),
        asset_id: asset_id.to_owned(),
        center_m: centre,
        size_m: DVec2::new(width, height),
        rotation_degrees: rotation,
        side,
        opacity,
    };
    placement.validate_panel(template)?;
    let points = outline(panel)?;
    let outside = placement
        .corners()
        .map_or(0, |c| c.iter().filter(|p| !inside(points, **p)).count());
    let overhang = if outside > 0 {
        format!(
            " {outside} of its 4 corners lie outside the piece: that part is cut off at the edge \
             (a smaller width_cm or another place keeps it whole)."
        )
    } else {
        String::new()
    };
    Ok(Build {
        done: format!(
            "Graphic {} on the {} of {}: {:.1} × {:.1} cm, centred {place}{}{}.{overhang} It is a \
             flat print that follows the drape; move or remove it with edit SetGraphic and \
             RemoveGraphic. Undoable",
            placement.id,
            match side {
                GraphicSide::Front => "front",
                GraphicSide::Back => "back",
            },
            panel.id,
            width * 100.,
            height * 100.,
            if rotation == 0. {
                String::new()
            } else {
                format!(", turned {rotation:.0}°")
            },
            if opacity < 1. {
                format!(", {:.0}% opaque", opacity * 100.)
            } else {
                String::new()
            },
        ),
        commands: vec![Command::SetGraphic { placement }],
        names: vec![],
        history_name: "Graphic",
        lay: None,
    })
}

/// Where the shape of an `attach_prop_3d` comes from; exactly one is named.
#[derive(Clone, Debug, PartialEq)]
pub enum PropSource {
    /// One of [`PROP_PRIMITIVES`], made here.
    Primitive,
    /// The name of an attached 3D file.
    Attachment(String),
    /// A plain 3D file name in Documents/FashionCraft.
    File(String),
}

/// The shape `attach_prop_3d` was asked for: a primitive, an attachment or a file, one of them.
pub fn prop_source(args: &Value) -> Result<PropSource, String> {
    let attachment = word(args, "attachment")?;
    let file = word(args, "file")?;
    match (word(args, "primitive")?, attachment, file) {
        (Some(_), None, None) => Ok(PropSource::Primitive),
        (None, Some(a), None) => Ok(PropSource::Attachment(a.to_owned())),
        (None, None, Some(f)) => Ok(PropSource::File(staged_file_name(f, &PROP_EXTENSIONS)?)),
        (None, None, None) => Err(format!(
            "Give the shape: a primitive ({}), an attachment (an attached 3D file) or a file (in \
             Documents/FashionCraft)",
            PROP_PRIMITIVES.join(", ")
        )),
        _ => Err("Give only one of primitive, attachment and file".into()),
    }
}

/// A box casing `w` × `h` × `d` metres, its back at Z = 0 and centred across, with a screen
/// sunk into the front face: a flat rim `bezel` wide, then a bevel down to the screen. Closed
/// and consistently wound, normals out.
fn casing(w: f64, h: f64, d: f64, bezel: f64) -> Result<Solid, String> {
    let recess = 0.35 * d;
    let slope = 0.5 * recess;
    let (hw, hh) = (0.5 * w, 0.5 * h);
    if hw - bezel - slope < 0.001 || hh - bezel - slope < 0.001 {
        return Err("The bezel leaves no room for a screen: use a smaller bezel_cm".into());
    }
    // Four rings of four corners, counterclockwise seen from the front: back, outer rim of
    // the front, inner rim of the front, screen.
    let mut vertices = Vec::new();
    for (hx, hy, z) in [
        (hw, hh, 0.),
        (hw, hh, d),
        (hw - bezel, hh - bezel, d),
        (hw - bezel - slope, hh - bezel - slope, d - recess),
    ] {
        for (sx, sy) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            vertices.push([(sx * hx) as f32, (sy * hy) as f32, z as f32]);
        }
    }
    let mut triangles = vec![[0, 2, 1], [0, 3, 2], [12, 13, 14], [12, 14, 15]];
    let mut quad = |a: u32, b: u32, c: u32, d: u32| {
        triangles.push([a, b, c]);
        triangles.push([a, c, d]);
    };
    for i in 0..4 {
        let j = (i + 1) % 4;
        quad(i, j, 4 + j, 4 + i);
        quad(4 + i, 4 + j, 8 + j, 8 + i);
        quad(8 + i, 8 + j, 12 + j, 12 + i);
    }
    Ok((vertices, triangles))
}

/// The solid made by turning `profile` (radius, height) about the Z axis in `sides` steps. The
/// profile runs from the back axis (radius 0) out along the back, over the outside and in
/// along the front to the front axis, so the normals point out. Radius 0 is a single point.
fn revolve(profile: &[(f64, f64)], sides: u32) -> Solid {
    let mut vertices = Vec::new();
    let mut first = Vec::new();
    for &(r, z) in profile {
        first.push(vertices.len() as u32);
        if r <= 0. {
            vertices.push([0., 0., z as f32]);
        } else {
            for i in 0..sides {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(sides);
                vertices.push([(r * a.cos()) as f32, (r * a.sin()) as f32, z as f32]);
            }
        }
    }
    let mut triangles = Vec::new();
    for k in 0..profile.len() - 1 {
        let (a, b) = (first[k], first[k + 1]);
        for i in 0..sides {
            let j = (i + 1) % sides;
            match (profile[k].0 <= 0., profile[k + 1].0 <= 0.) {
                (true, false) => triangles.push([a, b + j, b + i]),
                (false, true) => triangles.push([a + i, a + j, b]),
                (false, false) => {
                    triangles.push([a + i, a + j, b + j]);
                    triangles.push([a + i, b + j, b + i]);
                }
                (true, true) => {}
            }
        }
    }
    (vertices, triangles)
}

/// A built-in prop (see [`PROP_PRIMITIVES`]) sized by the arguments, in metres in the object's
/// own frame (back at Z = 0, front toward +Z, centred across): its label, vertices and
/// triangles.
pub fn prop_primitive(args: &Value) -> Result<PropShape, String> {
    let name = text(args, "primitive")?.to_ascii_lowercase();
    match name.as_str() {
        "box" | "screen_bezel" => {
            let w = bounded(args, "width_cm", 10., 0.5, 100.)? / 100.;
            let h = bounded(args, "height_cm", 7., 0.5, 100.)? / 100.;
            let d = bounded(args, "depth_cm", 1.5, 0.2, 50.)? / 100.;
            let bezel = bounded(args, "bezel_cm", 12. * w.min(h), 0.1, 20.)? / 100.;
            let (vertices, triangles) = casing(w, h, d, bezel)?;
            Ok(("Screen", vertices, triangles))
        }
        "speaker_cone" | "disc" => {
            let r = bounded(args, "diameter_cm", 5., 0.5, 100.)? / 200.;
            let d = bounded(args, "depth_cm", 1.5, 0.2, 50.)? / 100.;
            // Housing, a flat rim, then the cone sinking to a flat dust cap.
            let profile = [
                (0., 0.),
                (r, 0.),
                (r, d),
                (0.85 * r, d),
                (0.3 * r, 0.4 * d),
                (0., 0.4 * d),
            ];
            let (vertices, triangles) = revolve(&profile, 24);
            Ok(("Speaker", vertices, triangles))
        }
        "stud" | "dome" => {
            let r = bounded(args, "diameter_cm", 1.2, 0.5, 100.)? / 200.;
            let d = bounded(args, "depth_cm", 0.5, 0.2, 50.)? / 100.;
            let rings = 4;
            let mut profile = vec![(0., 0.), (r, 0.)];
            for k in 1..rings {
                let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / f64::from(rings);
                profile.push((r * a.cos(), d * a.sin()));
            }
            profile.push((0., d));
            let (vertices, triangles) = revolve(&profile, 16);
            Ok(("Stud", vertices, triangles))
        }
        other => Err(format!(
            "primitive '{other}': {}",
            PROP_PRIMITIVES.join(", ")
        )),
    }
}

/// A rigid 3D object fixed on a piece (`TrimKind::Object`) at `at_cm` or an `anchor`, turned
/// `turn_degrees` and sized by `scale`. Its shape is a built-in `primitive`, or `mesh` (a file
/// the caller loaded, with the name to use when `name` is left out).
pub fn attach_prop(
    template: &GarmentTemplate,
    args: &Value,
    mesh: Option<(&str, &crate::avatar::SurfaceMesh)>,
) -> Result<Build, String> {
    let panel = find_piece(template, text(args, "piece")?)?;
    let (centre, place) = spot(panel, args)?;
    let turn = bounded(args, "turn_degrees", 0., -3600., 3600.)?;
    let scale = bounded(args, "scale", 1., 0.01, 100.)?;
    let label = word(args, "name")?;
    let mut kind = match (word(args, "primitive")?, mesh) {
        (Some(_), Some(_)) => return Err("Give a primitive or a 3D file, not both".into()),
        (None, None) => {
            return Err(format!(
                "Give the shape: a primitive ({}) or a 3D file",
                PROP_PRIMITIVES.join(", ")
            ));
        }
        (Some(_), None) => {
            let (default_name, vertices, triangles) = prop_primitive(args)?;
            TrimKind::Object {
                name: label.unwrap_or(default_name).chars().take(120).collect(),
                center_m: centre,
                turn_degrees: 0.,
                scale: 1.,
                vertices,
                triangles,
            }
        }
        (None, Some((default_name, mesh))) => {
            trims::object_from_mesh(label.unwrap_or(default_name), mesh, centre)?
        }
    };
    let TrimKind::Object {
        name,
        turn_degrees,
        scale: kind_scale,
        vertices,
        ..
    } = &mut kind
    else {
        return Err("The prop could not be made".into());
    };
    (*turn_degrees, *kind_scale) = (turn, scale);
    let (lo, hi) = vertices.iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(lo, hi), v| {
            let v = glam::Vec3::from_array(*v).as_dvec3();
            (lo.min(v), hi.max(v))
        },
    );
    let size = (hi - lo) * scale;
    let (name, shown_size) = (name.clone(), size);
    let trim = Trim {
        id: unused_id("trim", |id| template.trims.iter().any(|t| t.id == id)),
        panel_id: panel.id.clone(),
        kind,
    };
    trim.validate().map_err(|e| {
        format!(
            "The prop would be {:.1} × {:.1} × {:.1} cm ({e}; props are at most {:.0} cm across): \
             lower scale",
            shown_size.x * 100.,
            shown_size.y * 100.,
            shown_size.z * 100.,
            trims::MAX_OBJECT_SIZE_M * 100.
        )
    })?;
    Ok(Build {
        done: format!(
            "Prop '{name}' ({}) fixed on {} {place}: {:.1} × {:.1} × {:.1} cm (width, length, \
             height off the cloth){}. A rigid object that follows the cloth's drape; undoable",
            trim.id,
            panel.id,
            size.x * 100.,
            size.y * 100.,
            size.z * 100.,
            if turn == 0. {
                String::new()
            } else {
                format!(", turned {turn:.0}°")
            },
        ),
        commands: vec![Command::SetTrim { trim }],
        names: vec![],
        history_name: "Prop",
        lay: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::garment::presets::{TshirtMeasurements, tshirt};
    use serde_json::json;

    fn shirt() -> GarmentTemplate {
        tshirt(&TshirtMeasurements::default(), 1).unwrap()
    }
    fn applied(t: &GarmentTemplate, build: Build) -> GarmentTemplate {
        super::applied(t, &build).unwrap()
    }

    #[test]
    fn copies_get_their_own_names_and_their_own_place_on_the_board() {
        let t = shirt();
        let id = t.panels[0].id.clone();
        let name = t.panels[0].name.clone();
        let mut after = authoring::apply(&t, Command::Duplicate { panel: id.clone() })
            .unwrap()
            .template;
        let copy = after.panels.last().unwrap().id.clone();
        // A copy given the same name as its original…
        after.panels.last_mut().unwrap().name = name.clone();
        after.panels.last_mut().unwrap().layout_2d = authoring::layout(&t, 0).into();
        name_new_pieces(&t, &mut after);
        spread_on_board(&mut after, std::slice::from_ref(&copy));
        let c = after.panels.iter().find(|p| p.id == copy).unwrap();
        assert_ne!(c.name, name, "a name of its own");
        let i = after.panels.iter().position(|p| p.id == copy).unwrap();
        let (lo, hi) = board_box(&after, i);
        for j in 0..after.panels.len() {
            if j != i {
                let (a, b) = board_box(&after, j);
                assert!(
                    lo.x >= b.x || hi.x <= a.x || lo.y >= b.y || hi.y <= a.y,
                    "overlaps {j}"
                );
            }
        }
    }

    // ---- trims, graphics and props ----

    fn trims_of(t: &GarmentTemplate) -> Vec<&Trim> {
        t.trims.iter().collect()
    }

    /// Mean distance of a path's points from the straight line through `a` and `b`.
    fn mean_distance_from_line(path: &[DVec2], a: DVec2, b: DVec2) -> f64 {
        let d = (b - a).normalize();
        path.iter()
            .map(|p| ((*p - a).x * d.y - (*p - a).y * d.x).abs())
            .sum::<f64>()
            / path.len() as f64
    }

    fn edge_ends(t: &GarmentTemplate, name: &str) -> (DVec2, DVec2) {
        segment(&t.panels[0], name).map(|(_, a, b)| (a, b)).unwrap()
    }

    fn front_points(t: &GarmentTemplate) -> Vec<DVec2> {
        t.panels[0].polygon.as_ref().unwrap().points.clone()
    }

    fn trim_path(trim: &Trim) -> &[DVec2] {
        match &trim.kind {
            TrimKind::Zipper { path_m, .. }
            | TrimKind::Piping { path_m, .. }
            | TrimKind::Topstitch { path_m, .. }
            | TrimKind::Fray { path_m, .. } => path_m,
            other => panic!("not a path trim: {other:?}"),
        }
    }

    #[test]
    fn three_sport_stripes_lie_parallel_inside_a_shoulder_in_one_undo_step() {
        let t = shirt();
        let front = t.panels[0].id.clone();
        let build = add_trim(
            &t,
            &json!({"piece": front, "kind": "piping", "segment": "shoulder-right",
                    "count": 3, "spacing_cm": 1.5}),
        )
        .unwrap();
        assert_eq!(build.commands.len(), 3, "one command per stripe");
        assert_eq!(build.history_name, "Piping");
        let after = applied(&t, build);
        let new: Vec<&Trim> = after.trims[t.trims.len()..].iter().collect();
        assert_eq!(new.len(), 3);
        let ids: Vec<&str> = new.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["trim_1", "trim_2", "trim_3"]);
        let (a, b) = edge_ends(&t, "shoulder-right");
        let depth: Vec<f64> = new
            .iter()
            .map(|trim| {
                let TrimKind::Piping { diameter_m, .. } = trim.kind else {
                    panic!("piping expected");
                };
                assert_eq!(diameter_m, 0.004, "piping is 0.4 cm by default");
                assert_eq!(trim.panel_id, front);
                trim.validate().unwrap();
                mean_distance_from_line(trim_path(trim), a, b)
            })
            .collect();
        // 0.4 cm inside the edge, then 1.5 cm further for each next stripe.
        for (k, d) in depth.iter().enumerate() {
            let want = 0.004 + 0.015 * k as f64;
            assert!(
                (d - want).abs() < 0.0015,
                "stripe {k}: {d} m, wanted {want}"
            );
        }
        // Every run lies on the cloth, and the new trims draw on the compiled cloth.
        let outline = &front_points(&t);
        assert!(
            new.iter()
                .all(|trim| trim_path(trim).iter().all(|p| inside(outline, *p)))
        );
        assert!(after.compile().is_ok());
    }

    #[test]
    fn a_zipper_topstitch_and_fray_get_the_sizes_the_tool_promises() {
        let t = shirt();
        let front = t.panels[0].id.clone();
        let one = |args: Value| {
            let after = applied(&t, add_trim(&t, &args).unwrap());
            after.trims.last().cloned().unwrap()
        };
        let zip = one(json!({"piece": front, "kind": "zipper", "segment": "hem"}));
        let TrimKind::Zipper {
            width_m,
            ref path_m,
        } = zip.kind
        else {
            panic!("zipper expected");
        };
        assert_eq!(width_m, 0.012);
        let (a, b) = edge_ends(&t, "hem");
        // The tape's edge lies on the cut edge: its middle is half the width inside.
        assert!((mean_distance_from_line(path_m, a, b) - 0.006).abs() < 0.0015);
        let wide = one(json!({"piece": front, "kind": "zipper", "segment": "hem",
                              "width_cm": 2.4, "offset_cm": 2}));
        let TrimKind::Zipper {
            width_m,
            ref path_m,
        } = wide.kind
        else {
            panic!("zipper expected");
        };
        assert_eq!(width_m, 0.024);
        assert!((mean_distance_from_line(path_m, a, b) - 0.02).abs() < 0.0015);

        let stitch = one(json!({"piece": front, "kind": "topstitch", "segment": "hem"}));
        assert!(matches!(
            stitch.kind,
            TrimKind::Topstitch { rows: 1, spacing_m, .. } if spacing_m == 0.003
        ));
        let rows = one(
            json!({"piece": front, "kind": "topstitch", "segment": "hem",
                              "rows": 3, "row_spacing_cm": 0.5}),
        );
        let TrimKind::Topstitch {
            rows, ref path_m, ..
        } = rows.kind
        else {
            panic!("topstitch expected");
        };
        assert_eq!(rows, 3);
        // The outer rows stay on the cloth: 0.5 cm either side of the middle row.
        assert!(mean_distance_from_line(path_m, a, b) >= 0.007 - 0.0015);

        let fray = one(json!({"piece": front, "kind": "fray", "segment": "hem"}));
        assert!(matches!(
            fray.kind,
            TrimKind::Fray { length_m, density_per_m, .. } if length_m == 0.012 && density_per_m == 400.
        ));
        let frayed = one(json!({"piece": front, "kind": "fray", "segment": "hem",
                                "length_cm": 3, "density_per_m": 800}));
        assert!(matches!(
            frayed.kind,
            TrimKind::Fray { length_m, density_per_m, .. } if length_m == 0.03 && density_per_m == 800.
        ));
    }

    #[test]
    fn a_trim_follows_an_explicit_path_and_refuses_what_does_not_fit() {
        let t = shirt();
        let front = &t.panels[0];
        let (lo, hi) = bounding_box(&front.polygon.as_ref().unwrap().points);
        let mid = (lo + hi) * 50.;
        let path: Vec<Value> = [(-5., 0.), (5., 0.), (5., 8.)]
            .iter()
            .map(|(dx, dy)| json!([mid.x + dx, mid.y + dy]))
            .collect();
        let build = add_trim(
            &t,
            &json!({"piece": front.id, "kind": "topstitch", "path_cm": path}),
        )
        .unwrap();
        let after = applied(&t, build);
        assert_eq!(trim_path(after.trims.last().unwrap()).len(), 3);
        let err = |args: Value| add_trim(&t, &args).err().unwrap_or_default();
        let p = front.id.as_str();
        assert!(
            err(json!({"piece": p, "kind": "zipper", "path_cm": [[-500, 0], [0, 0]]}))
                .contains("outside")
        );
        assert!(
            err(json!({"piece": p, "kind": "zipper", "segment": "hem", "path_cm": path}))
                .contains("not both")
        );
        assert!(err(json!({"piece": p, "kind": "zipper"})).contains("Say where"));
        assert!(err(json!({"piece": p, "kind": "zip", "segment": "hem"})).contains("kind 'zip'"));
        assert!(
            err(json!({"piece": p, "kind": "zipper", "segment": "nope"})).contains("segments are")
        );
        assert!(
            err(json!({"piece": p, "kind": "zipper", "path_cm": path, "count": 2}))
                .contains("goes with a segment")
        );
        assert!(
            err(json!({"piece": p, "kind": "zipper", "segment": "hem", "width_cm": 99}))
                .contains("width_cm")
        );
        assert!(
            err(json!({"piece": p, "kind": "piping", "segment": "hem", "count": 0}))
                .contains("count")
        );
        assert!(
            err(json!({"piece": p, "kind": "fray", "segment": "hem", "density_per_m": 5}))
                .contains("density_per_m")
        );
        assert!(
            err(json!({"piece": "nothing", "kind": "zipper", "segment": "hem"}))
                .contains("No piece")
        );
        // A run that cannot fit inside the piece is refused, not drawn on the air.
        let fit = add_trim(
            &t,
            &json!({"piece": p, "kind": "piping", "segment": "sleeve-under-right", "offset_cm": 30}),
        );
        assert!(fit.err().unwrap().contains("no room"));
    }

    #[test]
    fn new_trims_never_reuse_an_id() {
        let mut t = shirt();
        let front = t.panels[0].id.clone();
        t = applied(
            &t,
            buttons(&t, &json!({"piece": front, "at_cm": [10, 10], "count": 2})).unwrap(),
        );
        let ids: Vec<String> = trims_of(&t).iter().map(|x| x.id.clone()).collect();
        assert_eq!(ids, ["trim_1", "trim_2"]);
        let more = applied(
            &t,
            add_trim(
                &t,
                &json!({"piece": front, "kind": "piping", "segment": "hem", "count": 2}),
            )
            .unwrap(),
        );
        let ids: Vec<&str> = more.trims.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["trim_1", "trim_2", "trim_3", "trim_4"]);
    }

    #[test]
    fn anchors_name_places_on_the_piece() {
        let t = shirt();
        let points = &t.panels[0].polygon.as_ref().unwrap().points;
        let at = |name: &str| anchor_point(points, name).unwrap();
        for (name, _, _) in ANCHORS {
            assert!(inside(points, at(name)), "{name} is on the cloth");
        }
        let (lo, hi) = bounding_box(points);
        let centre = at("centre");
        assert!((centre - (lo + hi) / 2.).length() < 1e-9);
        assert_eq!(at("center"), centre, "either spelling");
        assert!(at("upper_centre").y < centre.y && at("lower_centre").y > centre.y);
        assert!(at("upper_left").x < centre.x && at("upper_right").x > centre.x);
        assert!(at("upper_left").y < centre.y && at("lower_right").y > centre.y);
        assert!(anchor_point(points, "under_the_arm").is_err());
        // A piece that is not a rectangle never gets a place off the cloth: an L shape's
        // lower right corner is empty.
        let l = [
            DVec2::new(0., 0.),
            DVec2::new(0.1, 0.),
            DVec2::new(0.1, 0.1),
            DVec2::new(0.4, 0.1),
            DVec2::new(0.4, 0.4),
            DVec2::new(0., 0.4),
        ];
        for (name, _, _) in ANCHORS {
            let p = anchor_point(&l, name).unwrap();
            assert!(inside(&l, p), "{name} {p}");
        }
    }

    #[test]
    fn a_graphic_is_centred_sized_and_kept_in_the_pictures_proportions() {
        let t = shirt();
        let front = t.panels[0].clone();
        let (lo, hi) = bounding_box(&front.polygon.as_ref().unwrap().points);
        // A 2:1 picture, 12 cm wide by default, in the middle of the piece.
        let build = place_graphic(&t, &json!({"piece": front.id}), "image_7", (400, 200)).unwrap();
        assert_eq!(build.commands.len(), 1);
        let Command::SetGraphic { placement } = &build.commands[0] else {
            panic!("a graphic placement expected");
        };
        assert_eq!(placement.id, "graphic_1");
        assert_eq!(placement.asset_id, "image_7");
        assert_eq!(placement.panel_id, front.id);
        assert!((placement.center_m - (lo + hi) / 2.).length() < 1e-9);
        assert!((placement.size_m - DVec2::new(0.12, 0.06)).length() < 1e-12);
        assert_eq!(
            (
                placement.rotation_degrees,
                placement.side,
                placement.opacity
            ),
            (0., GraphicSide::Front, 1.)
        );
        placement.validate_panel(&t).unwrap();
        let after = applied(&t, build);
        assert_eq!(after.graphics.len(), 1);
        // Options, and the next id is a new one.
        let build = place_graphic(
            &after,
            &json!({"piece": front.id, "anchor": "upper_left", "width_cm": 8, "rotation_degrees": 30,
                    "side": "back", "opacity": 0.5}),
            "image_7",
            (100, 100),
        )
        .unwrap();
        let Command::SetGraphic { placement } = &build.commands[0] else {
            panic!("a graphic placement expected");
        };
        assert_eq!(placement.id, "graphic_2");
        assert_eq!(
            placement.center_m,
            anchor_point(&front.polygon.as_ref().unwrap().points, "upper_left").unwrap()
        );
        assert!((placement.size_m - DVec2::new(0.08, 0.08)).length() < 1e-12);
        assert_eq!(
            (
                placement.rotation_degrees,
                placement.side,
                placement.opacity
            ),
            (30., GraphicSide::Back, 0.5)
        );
        // An explicit height stretches the picture.
        let build = place_graphic(
            &t,
            &json!({"piece": front.id, "at_cm": [(lo.x + hi.x) * 50., (lo.y + hi.y) * 50.],
                    "width_cm": 20, "height_cm": 3}),
            "image_1",
            (100, 100),
        )
        .unwrap();
        let Command::SetGraphic { placement } = &build.commands[0] else {
            panic!("a graphic placement expected");
        };
        assert!((placement.size_m - DVec2::new(0.2, 0.03)).length() < 1e-12);
    }

    #[test]
    fn a_graphic_is_refused_off_the_piece_and_says_when_it_overhangs() {
        let t = shirt();
        let p = t.panels[0].id.as_str();
        let place = |args: Value| place_graphic(&t, &args, "image_1", (100, 100));
        let err = |args: Value| place(args).err().unwrap_or_default();
        assert!(err(json!({"piece": p, "at_cm": [-300, -300]})).contains("outside"));
        assert!(
            err(json!({"piece": p, "at_cm": [10, 10], "anchor": "centre"})).contains("not both")
        );
        assert!(err(json!({"piece": p, "opacity": 1.5})).contains("opacity"));
        assert!(err(json!({"piece": p, "side": "inside"})).contains("front or back"));
        assert!(err(json!({"piece": p, "width_cm": 0})).contains("width_cm"));
        assert!(err(json!({"piece": p, "rotation_degrees": "tilt"})).contains("rotation_degrees"));
        assert!(err(json!({"piece": p, "anchor": "nowhere"})).contains("anchor"));
        assert!(place_graphic(&t, &json!({"piece": p}), "image_1", (0, 10)).is_err());
        assert!(place_graphic(&t, &json!({"piece": p}), "bad id", (10, 10)).is_err());
        let small = place(json!({"piece": p, "width_cm": 5})).unwrap();
        assert!(!small.done.contains("corners"), "{}", small.done);
        let big = place(json!({"piece": p, "width_cm": 150})).unwrap();
        assert!(big.done.contains("corners lie outside"), "{}", big.done);
    }

    #[test]
    fn a_picture_comes_from_one_place_and_only_plain_names_in_the_documents_folder() {
        use ImageSource::*;
        let source = |args: Value| image_source(&args);
        assert_eq!(
            source(json!({"attachment": "logo.png"})).unwrap(),
            Attachment("logo.png".into())
        );
        assert_eq!(
            source(json!({"file": "Badge.PNG"})).unwrap(),
            File("Badge.PNG".into())
        );
        assert_eq!(
            source(json!({"swatch_rgb": [255, 0, 16], "shape": "circle"})).unwrap(),
            Swatch {
                rgb: [255, 0, 16],
                circle: true
            }
        );
        assert_eq!(
            source(json!({"swatch_rgb": [1.0, 2, 3]})).unwrap(),
            Swatch {
                rgb: [1, 2, 3],
                circle: false
            }
        );
        for bad in [
            "../secret.png",
            "..\\secret.png",
            "a/b.png",
            "a\\b.png",
            "..png",
            "a..b.png",
            ".hidden.png",
            "C:logo.png",
            "/etc/logo.png",
            "",
            "logo.gif",
            "logo",
        ] {
            assert!(
                source(json!({ "file": bad })).is_err(),
                "'{bad}' must be refused"
            );
        }
        assert!(source(json!({})).is_err());
        assert!(source(json!({"file": "a.png", "attachment": "b.png"})).is_err());
        assert!(source(json!({"file": "a.png", "swatch_rgb": [0, 0, 0]})).is_err());
        assert!(source(json!({"swatch_rgb": [0, 0, 256]})).is_err());
        assert!(source(json!({"swatch_rgb": [0, 0]})).is_err());
        assert!(source(json!({"swatch_rgb": [0, 0, 1.5]})).is_err());
        assert!(source(json!({"swatch_rgb": [0, 0, 0], "shape": "star"})).is_err());
        assert!(source(json!({"file": "a.png", "shape": "circle"})).is_err());
    }

    #[test]
    fn a_swatch_is_a_clean_png_and_staged_names_follow_the_pixels() {
        let decode = |png: &[u8]| image::load_from_memory(png).unwrap().to_rgba8();
        let rect = decode(&swatch_png([200, 30, 60], false).unwrap());
        assert_eq!(rect.dimensions(), (SWATCH_PX, SWATCH_PX));
        assert!(rect.pixels().all(|p| p.0 == [200, 30, 60, 255]));
        let circle = decode(&swatch_png([200, 30, 60], true).unwrap());
        let n = SWATCH_PX - 1;
        assert_eq!(circle.get_pixel(0, 0)[3], 0, "the corner is clear");
        assert_eq!(circle.get_pixel(n, n)[3], 0);
        assert_eq!(
            circle.get_pixel(SWATCH_PX / 2, SWATCH_PX / 2).0,
            [200, 30, 60, 255]
        );
        assert!(circle.pixels().all(|p| p.0[..3] == [200, 30, 60]));
        assert_eq!(swatch_name([200, 30, 60], true), "swatch-c81e3c-circle.png");
        assert_eq!(swatch_name([0, 0, 0], false), "swatch-000000-rect.png");
        let a = staged_png_name("my logo (2).png", b"one");
        assert_eq!(a, staged_png_name("my logo (2).png", b"one"));
        assert_ne!(
            a,
            staged_png_name("my logo (2).png", b"two"),
            "same name, other pixels"
        );
        assert!(a.starts_with("my-logo--2--") && a.ends_with(".png"), "{a}");
        assert!(staged_file_name(&a, &GRAPHIC_EXTENSIONS).is_ok(), "{a}");
        assert!(staged_png_name("", b"x").starts_with("image-"));
        assert!(staged_png_name(&"é".repeat(300), b"x").len() < 60);
    }

    /// Every edge of the surface is used once each way (closed, consistently wound), with
    /// positive volume (normals out), and no triangle is flat.
    fn assert_solid(vertices: &[[f32; 3]], triangles: &[[u32; 3]]) {
        use std::collections::HashMap;
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        let mut volume = 0.;
        for t in triangles {
            for k in 0..3 {
                *edges.entry((t[k], t[(k + 1) % 3])).or_default() += 1;
            }
            let [a, b, c] = t.map(|i| glam::Vec3::from_array(vertices[i as usize]).as_dvec3());
            assert!((b - a).cross(c - a).length() > 1e-12, "flat triangle {t:?}");
            volume += a.dot(b.cross(c)) / 6.;
        }
        for ((a, b), n) in &edges {
            assert_eq!(*n, 1, "edge {a}->{b} used {n} times the same way");
            assert!(
                edges.contains_key(&(*b, *a)),
                "edge {a}->{b} has no partner: not closed"
            );
        }
        assert!(volume > 0., "normals point in (volume {volume})");
    }

    fn extent_cm(vertices: &[[f32; 3]]) -> [f64; 3] {
        let mut out = [0.; 3];
        for (axis, e) in out.iter_mut().enumerate() {
            let values = vertices.iter().map(|v| f64::from(v[axis]));
            let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
                (l.min(v), h.max(v))
            });
            *e = (hi - lo) * 100.;
        }
        out
    }

    #[test]
    fn the_built_in_props_are_closed_solids_resting_on_the_cloth() {
        for (primitive, args, size_cm) in [
            ("box", json!({}), [10., 7., 1.5]),
            (
                "screen_bezel",
                json!({"width_cm": 20, "height_cm": 15, "depth_cm": 6, "bezel_cm": 2}),
                [20., 15., 6.],
            ),
            ("speaker_cone", json!({}), [5., 5., 1.5]),
            (
                "disc",
                json!({"diameter_cm": 12, "depth_cm": 2}),
                [12., 12., 2.],
            ),
            ("stud", json!({}), [1.2, 1.2, 0.5]),
            (
                "dome",
                json!({"diameter_cm": 3, "depth_cm": 1}),
                [3., 3., 1.],
            ),
        ] {
            let mut args = args;
            args["primitive"] = json!(primitive);
            let (name, vertices, triangles) = prop_primitive(&args).unwrap();
            assert!(!name.is_empty());
            assert!(triangles.len() <= trims::MAX_OBJECT_TRIANGLES);
            assert_solid(&vertices, &triangles);
            // Back at Z = 0, nothing below it, the size asked for.
            let lowest = vertices.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
            assert_eq!(lowest, 0., "{primitive}: the back lies on the cloth");
            let got = extent_cm(&vertices);
            for k in 0..3 {
                // Each of the three round props has the same width and length.
                assert!(
                    (got[k] - size_cm[k]).abs() < 0.05 * size_cm[k].max(1.),
                    "{primitive} axis {k}: {got:?} vs {size_cm:?}"
                );
            }
            // Centred across.
            let middle: f64 =
                vertices.iter().map(|v| f64::from(v[0])).sum::<f64>() / vertices.len() as f64;
            assert!(
                middle.abs() < 1e-3,
                "{primitive} is off-centre by {middle} m"
            );
        }
    }

    #[test]
    fn a_screen_casing_has_a_recessed_screen_below_its_rim() {
        let (_, vertices, _) = prop_primitive(
            &json!({"primitive": "screen_bezel", "width_cm": 10, "height_cm": 8, "depth_cm": 2}),
        )
        .unwrap();
        let mut heights: Vec<f32> = vertices.iter().map(|v| v[2]).collect();
        heights.sort_by(f32::total_cmp);
        heights.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
        // Back, screen (sunk 35% of the depth), rim and outer front.
        assert_eq!(heights.len(), 3, "{heights:?}");
        assert!((f64::from(heights[1]) - 0.02 * 0.65).abs() < 1e-6);
        assert!((f64::from(heights[2]) - 0.02).abs() < 1e-6);
        // The screen is smaller than the casing by the bezel and the bevel.
        let screen_x = vertices
            .iter()
            .filter(|v| (f64::from(v[2]) - 0.013).abs() < 1e-6)
            .map(|v| v[0].abs())
            .fold(0., f32::max);
        assert!(f64::from(screen_x) < 0.05 - 0.009);
        assert!(
            prop_primitive(
                &json!({"primitive": "box", "width_cm": 4, "height_cm": 4, "bezel_cm": 2})
            )
            .err()
            .unwrap()
            .contains("bezel")
        );
    }

    #[test]
    fn a_prop_is_fixed_where_asked_with_its_turn_scale_and_label() {
        let t = shirt();
        let front = &t.panels[0];
        let points = &front.polygon.as_ref().unwrap().points;
        let build = attach_prop(
            &t,
            &json!({"piece": front.id, "primitive": "screen_bezel", "anchor": "upper_right",
                    "turn_degrees": 15, "scale": 1.5, "name": "CRT screen"}),
            None,
        )
        .unwrap();
        assert_eq!(build.commands.len(), 1);
        let Command::SetTrim { trim } = &build.commands[0] else {
            panic!("a trim expected");
        };
        assert_eq!(
            (trim.id.as_str(), trim.panel_id.as_str()),
            ("trim_1", front.id.as_str())
        );
        let TrimKind::Object {
            name,
            center_m,
            turn_degrees,
            scale,
            ..
        } = &trim.kind
        else {
            panic!("an object expected");
        };
        assert_eq!(name, "CRT screen");
        assert_eq!(*center_m, anchor_point(points, "upper_right").unwrap());
        assert_eq!((*turn_degrees, *scale), (15., 1.5));
        trim.validate().unwrap();
        assert!(
            build.done.contains("CRT screen") && build.done.contains("turned 15"),
            "{}",
            build.done
        );
        let after = applied(&t, build);
        assert!(after.compile().is_ok());
        // Default labels, an explicit place, and the next id.
        let (lo, hi) = bounding_box(points);
        let build = attach_prop(
            &after,
            &json!({"piece": front.id, "primitive": "speaker_cone",
                    "at_cm": [(lo.x + hi.x) * 50., (lo.y + hi.y) * 50.]}),
            None,
        )
        .unwrap();
        let Command::SetTrim { trim } = &build.commands[0] else {
            panic!("a trim expected");
        };
        assert_eq!(trim.id, "trim_2");
        assert!(
            matches!(&trim.kind, TrimKind::Object { name, scale, .. } if name == "Speaker" && *scale == 1.)
        );
    }

    #[test]
    fn a_prop_from_a_3d_file_goes_through_the_trim_importer() {
        let t = shirt();
        let front = &t.panels[0];
        // A 4 × 2 × 1 cube-ish slab in centimetres whose thin axis is Y.
        let corners: Vec<DVec3> = (0..8)
            .map(|i| {
                DVec3::new(
                    (i & 1) as f64 * 4.,
                    ((i >> 1) & 1) as f64 * 1.,
                    ((i >> 2) & 1) as f64 * 2.,
                )
            })
            .collect();
        let quads = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        let mesh = crate::avatar::SurfaceMesh {
            vertices: corners,
            triangles: quads
                .iter()
                .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
                .collect(),
        };
        let build = attach_prop(
            &t,
            &json!({"piece": front.id, "anchor": "centre", "scale": 2}),
            Some(("buckle", &mesh)),
        )
        .unwrap();
        let Command::SetTrim { trim } = &build.commands[0] else {
            panic!("a trim expected");
        };
        let TrimKind::Object {
            name,
            vertices,
            scale,
            ..
        } = &trim.kind
        else {
            panic!("an object expected");
        };
        assert_eq!((name.as_str(), *scale), ("buckle", 2.));
        // Centimetres became metres and the thinnest axis points out of the cloth.
        let size = extent_cm(vertices);
        assert!((size[2] - 1.).abs() < 1e-3, "{size:?}");
        assert!((size[0].max(size[1]) - 4.).abs() < 1e-3, "{size:?}");
        let lowest = vertices.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
        assert_eq!(lowest, 0.);
        // A name given wins over the file's.
        let named = attach_prop(
            &t,
            &json!({"piece": front.id, "name": "Sleeve speaker"}),
            Some(("buckle", &mesh)),
        )
        .unwrap();
        assert!(named.done.contains("Sleeve speaker"));
    }

    #[test]
    fn a_prop_names_one_shape_and_stays_on_the_piece_and_within_two_metres() {
        let t = shirt();
        let p = t.panels[0].id.as_str();
        let attach = |args: Value| attach_prop(&t, &args, None).err().unwrap_or_default();
        assert!(attach(json!({"piece": p})).contains("Give the shape"));
        assert!(attach(json!({"piece": p, "primitive": "cube"})).contains("primitive 'cube'"));
        assert!(
            attach(json!({"piece": p, "primitive": "box", "at_cm": [-400, 0]})).contains("outside")
        );
        assert!(
            attach(json!({"piece": p, "primitive": "box", "at_cm": [1, 1], "anchor": "centre"}))
                .contains("not both")
        );
        assert!(attach(json!({"piece": p, "primitive": "box", "scale": 500})).contains("scale"));
        assert!(attach(json!({"piece": p, "primitive": "box", "width_cm": 100, "height_cm": 100, "scale": 5}))
            .contains("at most 200 cm"));
        assert!(
            attach(json!({"piece": p, "primitive": "box", "turn_degrees": "left"}))
                .contains("turn_degrees")
        );
        assert!(attach(json!({"piece": p, "primitive": "stud", "name": 5})).contains("name"));
        let mesh = crate::avatar::SurfaceMesh {
            vertices: vec![DVec3::ZERO, DVec3::X, DVec3::Y],
            triangles: vec![[0, 1, 2]],
        };
        assert!(
            attach_prop(
                &t,
                &json!({"piece": p, "primitive": "box"}),
                Some(("x", &mesh))
            )
            .err()
            .unwrap()
            .contains("not both")
        );
    }

    #[test]
    fn a_prop_names_its_source_once_and_never_a_path() {
        use PropSource::*;
        let source = |args: Value| prop_source(&args);
        assert_eq!(source(json!({"primitive": "stud"})).unwrap(), Primitive);
        assert_eq!(
            source(json!({"attachment": "speaker.glb"})).unwrap(),
            Attachment("speaker.glb".into())
        );
        assert_eq!(
            source(json!({"file": "Speaker.OBJ"})).unwrap(),
            File("Speaker.OBJ".into())
        );
        for bad in [
            "../x.obj", "a/x.obj", "a\\x.obj", "x..obj", "x.exe", "x", ".x.obj", "~/x.obj",
        ] {
            assert!(
                source(json!({ "file": bad })).is_err(),
                "'{bad}' must be refused"
            );
        }
        for ext in PROP_EXTENSIONS {
            assert!(
                source(json!({"file": format!("part.{ext}")})).is_ok(),
                "{ext}"
            );
        }
        assert!(source(json!({})).is_err());
        assert!(source(json!({"primitive": "box", "file": "a.obj"})).is_err());
        assert!(source(json!({"file": "a.obj", "attachment": "b.obj"})).is_err());
    }

    #[test]
    fn bending_a_segment_moves_its_middle_by_the_bulge() {
        let t = shirt();
        let front = &t.panels[0];
        let edge = front.polygon.as_ref().unwrap().edges[0].clone();
        let before = authoring::edge_length(front.polygon.as_ref().unwrap(), &edge).unwrap();
        let build = bend_segment(
            &t,
            &json!({"piece": front.id, "segment": edge, "bulge_cm": 2.0}),
        )
        .unwrap();
        let after = applied(&t, build);
        let p = after.panels[0].polygon.as_ref().unwrap();
        assert!(p.curves.contains_key(&edge));
        assert!(authoring::edge_length(p, &edge).unwrap() > before);
    }

    #[test]
    fn a_patch_pocket_is_cut_stitched_on_three_sides_and_laid_on_the_piece() {
        let t = shirt();
        let front = t.panels[0].clone();
        let size = crate::agent_ops::piece_size(&front);
        let lo = front
            .polygon
            .as_ref()
            .unwrap()
            .points
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |a, b| a.min(*b));
        let centre = (lo + size / 2.) * 100.;
        let build = add_detail(
            &t,
            &json!({"kind": "patch_pocket", "piece": front.id, "width_cm": 14, "height_cm": 15,
                    "centre_cm": [centre.x, centre.y]}),
        )
        .unwrap();
        let lay_spec = build.lay.clone().unwrap();
        let after = applied(&t, build);
        assert_eq!(after.panels.len(), t.panels.len() + 1);
        assert_eq!(after.seams.len(), t.seams.len() + 1);
        // Two new pieces never start in the same place.
        let again = add_detail(
            &after,
            &json!({"kind": "patch_pocket", "piece": front.id, "width_cm": 10, "height_cm": 10,
                    "centre_cm": [centre.x, centre.y + 20.]}),
        )
        .unwrap();
        let twice = applied(&after, again);
        let [p1, p2] = [
            &twice.panels[twice.panels.len() - 2],
            &twice.panels[twice.panels.len() - 1],
        ];
        assert!(p1.placement.translation.distance(p2.placement.translation) > 0.05);
        assert_ne!(p1.layout_2d, p2.layout_2d);
        // Both sides measure the same: no "unequal seam" warning for the stitching line.
        let warnings = crate::agent_ops::warnings(&after, None);
        assert!(
            !warnings.iter().any(|w| w.contains("without ease")),
            "{warnings:?}"
        );
        let garment = after.compile().unwrap();
        let mut x = garment.initial_state.x.clone();
        let axis = DVec3::ZERO;
        for (v, p) in lay(&garment, &x.clone(), &lay_spec, 0.004, axis) {
            x[v] = p;
        }
        // Sewn the right way round, the pocket's stitched sides start next to their line.
        let seam = garment.seams.last().unwrap();
        let gap = seam.max_gap(&x);
        assert!(gap < 0.02, "pocket seam starts {gap} m apart");
        // And it starts clear of the piece it lies on.
        let mut state = garment.initial_state.clone();
        state.x = x.clone();
        if let Err(e) =
            crate::vbd::VbdSolver::new(std::sync::Arc::new(garment.clone()), None, &state)
        {
            panic!("the pocket does not start clear: {e}");
        }
    }

    #[test]
    fn a_band_collar_is_as_long_as_the_neckline_it_is_sewn_to() {
        let t = shirt();
        // The front's neckline: three segments in a row (given in any direction).
        let front = &t.panels[0];
        let neck = ["neck-right", "neck-bottom", "neck-left"];
        let segments: Vec<Value> = neck
            .iter()
            .map(|e| json!({"piece": front.id, "segment": e}))
            .collect();
        let build = add_detail(
            &t,
            &json!({"kind": "band_collar", "segments": segments.clone(), "height_cm": 4}),
        )
        .unwrap();
        assert!(matches!(build.lay, Some(Lay::Up { .. })));
        let after = applied(&t, build);
        let collar = after.panels.last().unwrap();
        let q = front.polygon.as_ref().unwrap();
        let expected: f64 = neck
            .iter()
            .map(|e| authoring::edge_length(q, e).unwrap())
            .sum();
        let size = crate::agent_ops::piece_size(collar);
        assert!((size.x - expected).abs() < 1e-6 && (size.y - 0.04).abs() < 1e-6);
        let garment = after.compile().unwrap();
        let seam = garment
            .seams
            .iter()
            .find(|s| s.id == after.seams.last().unwrap().id)
            .unwrap();
        // Laid standing on the neckline, the collar's bottom starts on it, end to end.
        let lay_spec = add_detail(
            &t,
            &json!({"kind": "band_collar", "segments": segments, "height_cm": 4}),
        )
        .unwrap()
        .lay
        .unwrap();
        let mut x = garment.initial_state.x.clone();
        for (v, p) in lay(&garment, &x.clone(), &lay_spec, 0.004, DVec3::ZERO) {
            x[v] = p;
        }
        let gap = seam.max_gap(&x);
        assert!(gap < 0.02, "collar seam starts {gap} m apart");
    }

    #[test]
    fn a_ruffle_hangs_gathered_from_the_hem() {
        let t = crate::garment::presets::dress(&Default::default(), 1).unwrap();
        let args = json!({"kind": "ruffle", "height_cm": 18, "segments": [
            {"piece": "front", "segment": "hem"}, {"piece": "back", "segment": "hem"}]});
        let build = add_detail(&t, &args).unwrap();
        let spec = build.lay.clone().unwrap();
        let after = applied(&t, build);
        let ruffle = after.panels.last().unwrap();
        let hem: f64 = ["front", "back"]
            .iter()
            .map(|p| {
                let q = t.panels.iter().find(|x| &x.id == p).unwrap();
                authoring::edge_length(q.polygon.as_ref().unwrap(), "hem").unwrap()
            })
            .sum();
        let size = crate::agent_ops::piece_size(ruffle);
        assert!((size.x - 1.6 * hem).abs() < 1e-6, "{} vs {hem}", size.x);
        assert!((size.y - 0.18).abs() < 1e-6);
        let garment = after.compile().unwrap();
        let seam = garment
            .seams
            .iter()
            .find(|s| s.id == after.seams.last().unwrap().id)
            .unwrap();
        let mut x = garment.initial_state.x.clone();
        let hem_y = garment
            .panels
            .iter()
            .filter(|p| p.id == "front")
            .flat_map(|p| p.vertices.clone())
            .map(|v| x[v].y)
            .fold(f64::INFINITY, f64::min);
        let range = garment.panels.iter().find(|p| p.id == ruffle.id).unwrap();
        for (v, p) in lay(&garment, &x.clone(), &spec, 0.004, DVec3::ZERO) {
            x[v] = p;
        }
        // Its top on the hem, within its folds (the side seams of a garment not yet draped
        // are open: the ends there are further), the rest below it.
        let mut gaps: Vec<f64> = seam.probes.iter().map(|p| p.gap(&x).length()).collect();
        gaps.sort_by(f64::total_cmp);
        let median = gaps[gaps.len() / 2];
        assert!(median < 0.045, "ruffle seam starts {median} m apart");
        let top = range
            .vertices
            .clone()
            .map(|v| x[v].y)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((top - hem_y).abs() < 0.02, "top {top} hem {hem_y}");
        let bottom = range
            .vertices
            .clone()
            .map(|v| x[v].y)
            .fold(f64::INFINITY, f64::min);
        assert!((top - bottom - 0.18).abs() < 0.02, "{top} {bottom}");
    }

    #[test]
    fn ruffles_are_found_from_their_seams_hosts_first() {
        let t = crate::garment::presets::dress(&Default::default(), 1).unwrap();
        let upper = add_detail(
            &t,
            &json!({"kind": "ruffle", "height_cm": 14, "segments": [
                {"piece": "front", "segment": "hem"}, {"piece": "back", "segment": "hem"}]}),
        )
        .unwrap();
        let t = applied(&t, upper);
        let first = t.panels.last().unwrap().id.clone();
        let lower = add_detail(
            &t,
            &json!({"kind": "ruffle", "height_cm": 12, "fullness": 1.3,
                    "segments": [{"piece": first, "segment": "edge_3"}]}),
        )
        .unwrap();
        let t = applied(&t, lower);
        let second = t.panels.last().unwrap().id.clone();
        let found: Vec<(String, f64)> = hanging_details(&t)
            .into_iter()
            .map(|l| match l {
                Lay::Down {
                    piece, fullness, ..
                } => (piece, fullness),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, first);
        assert_eq!(found[1].0, second);
        assert!((found[0].1 - 1.6).abs() < 1e-6 && (found[1].1 - 1.3).abs() < 1e-6);
    }

    #[test]
    fn a_neckline_given_in_any_order_is_followed_around_the_neck() {
        let t = crate::garment::presets::shirt(&Default::default(), 1).unwrap();
        let seg = |p: &str, e: &str| json!({"piece": p, "segment": e});
        let args = json!({"segments": [
            seg("front", "neck-bottom"), seg("front", "neck-left"), seg("back", "neck-left"),
            seg("back", "neck-bottom"), seg("back", "neck-right"), seg("front", "neck-right"),
        ]});
        let chain = segment_chain(&t, &args).unwrap();
        let names: Vec<String> = chain
            .iter()
            .map(|r| format!("{}.{}", r.panel, r.edge.as_deref().unwrap_or("")))
            .collect();
        // From the front's bottom along one side, over the shoulder, round the back, and back
        // over the other shoulder.
        assert_eq!(names[0], "front.neck-bottom");
        assert!(names[1].starts_with("front.neck-"), "{names:?}");
        assert!(names[2].starts_with("back."), "{names:?}");
        assert_eq!(names[3], "back.neck-bottom", "{names:?}");
        assert!(names[4].starts_with("back."), "{names:?}");
        assert!(names[5].starts_with("front.neck-"), "{names:?}");
        assert_ne!(names[1], names[5]);
    }

    #[test]
    fn a_collar_round_the_whole_neckline_starts_clear_of_itself() {
        let t = crate::garment::presets::shirt(&Default::default(), 1).unwrap();
        let seg = |p: &str, e: &str| json!({"piece": p, "segment": e});
        let build = add_detail(
            &t,
            &json!({"kind": "band_collar", "height_cm": 3.5, "segments": [
                seg("front", "neck-bottom"), seg("front", "neck-left"), seg("back", "neck-left"),
                seg("back", "neck-bottom"), seg("back", "neck-right"), seg("front", "neck-right"),
            ]}),
        )
        .unwrap();
        let spec = build.lay.clone().unwrap();
        let after = applied(&t, build);
        let garment = after.compile().unwrap();
        let mut state = garment.initial_state.clone();
        let x = state.x.clone();
        for (v, p) in lay(&garment, &x, &spec, 0.008, DVec3::new(0., 1.2, 0.)) {
            state.x[v] = p;
        }
        if let Err(e) =
            crate::vbd::VbdSolver::new(std::sync::Arc::new(garment.clone()), None, &state)
        {
            panic!("the collar does not start clear: {e}");
        }
    }

    #[test]
    fn a_placket_lies_along_its_segment() {
        let t = shirt();
        let front = &t.panels[0];
        let polygon = front.polygon.as_ref().unwrap();
        // An unsewn segment of the front.
        let edge = polygon
            .edges
            .iter()
            .find(|e| {
                !t.seams.iter().any(|s| {
                    s.references()
                        .any(|r| r.panel == front.id && r.edge.as_deref() == Some(e.as_str()))
                })
            })
            .cloned()
            .expect("an unsewn segment");
        let build = add_detail(
            &t,
            &json!({"kind": "placket", "piece": front.id, "segment": edge, "width_cm": 3}),
        )
        .unwrap();
        let lay_spec = build.lay.clone().unwrap();
        let after = applied(&t, build);
        let garment = after.compile().unwrap();
        let mut x = garment.initial_state.x.clone();
        for (v, p) in lay(&garment, &x.clone(), &lay_spec, 0.004, DVec3::ZERO) {
            x[v] = p;
        }
        let seam = garment.seams.last().unwrap();
        let gap = seam.max_gap(&x);
        assert!(gap < 0.02, "placket seam starts {gap} m apart");
    }

    #[test]
    fn buttons_lines_and_moves_are_one_step_each() {
        let t = shirt();
        let id = t.panels[0].id.clone();
        let after = applied(
            &t,
            buttons(
                &t,
                &json!({"piece": id, "at_cm": [20, 10], "count": 5, "spacing_cm": [0, 8]}),
            )
            .unwrap(),
        );
        assert_eq!(after.trims.len(), t.trims.len() + 5);
        let lo = t.panels[0]
            .polygon
            .as_ref()
            .unwrap()
            .points
            .iter()
            .fold(DVec2::splat(f64::INFINITY), |a, b| a.min(*b));
        let mid = (lo + crate::agent_ops::piece_size(&t.panels[0]) / 2.) * 100.;
        let after = applied(
            &t,
            internal_line(
                &t,
                &json!({"piece": id, "points_cm": [[mid.x - 5., mid.y], [mid.x + 5., mid.y + 10.]]}),
            )
            .unwrap(),
        );
        assert_eq!(
            after.panels[0].polygon.as_ref().unwrap().lines.len(),
            t.panels[0].polygon.as_ref().unwrap().lines.len() + 1
        );
        let after = applied(
            &t,
            move_on_board(
                &t,
                &json!({"piece": id, "move_cm": [5, 0], "rotate_degrees": 90}),
            )
            .unwrap(),
        );
        assert_eq!(after.panels[0].layout_rotation_degrees, 90.);
        let moved = move_in_3d(
            &t,
            &json!({"piece": id, "move_cm": [0, 10, 0]}),
            DVec3::ZERO,
        )
        .unwrap();
        let after = applied(&t, moved);
        let dy = after.panels[0].placement.translation.y - t.panels[0].placement.translation.y;
        assert!((dy - 0.1).abs() < 1e-9);
    }
}
