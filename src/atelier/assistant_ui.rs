//! Window › Assistant: a chat with Claude, ChatGPT, Gemini or a local model that works in the
//! open project. The conversation runs on its own thread (see `fashioncraft::assistant`); its
//! tools run here, on the window's queue, like an MCP client's (see `agent_hub`).
#[path = "antigravity_cli.rs"]
mod antigravity_cli;
#[path = "claude_cli.rs"]
mod claude_cli;
#[path = "cli_process.rs"]
mod cli_process;
#[path = "codex_cli.rs"]
mod codex_cli;
#[path = "gemini_cli.rs"]
mod gemini_cli;

use super::agent_hub::{Job, QUEUED, wait_for};
use super::assistant_keys::{self, Source};
use super::vicu::{self, AssistantState};
use super::*;
use fashioncraft::agent::ToolResult;
use fashioncraft::assistant::{Conversation, Event, Provider, Settings, Transport, describe_error};
use fashioncraft::attachments::{self, Attachment};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc,
};

/// Widest a screenshot shows in the transcript, points.
const PICTURE_WIDTH: f32 = 300.;
/// Height of the row of attachments under the message (it scrolls sideways).
const CHIPS_HEIGHT: f32 = 40.;
/// Tallest the message field grows before it scrolls.
const INPUT_MAX_HEIGHT: f32 = 120.;

pub(super) struct AssistantUi {
    pub(super) open: bool,
    input: String,
    entries: Vec<Entry>,
    /// Shared with the turn's thread while one runs.
    conversation: Arc<Mutex<Conversation>>,
    worker: Option<Worker>,
    /// The key for the provider it was looked up for (lookups can ask the keychain).
    key: Option<(Provider, String, Source)>,
    key_input: String,
    key_message: Option<String>,
    show_connection: bool,
    /// Development builds: FASHIONCRAFT_ASSISTANT_SEND was looked at.
    test_message_checked: bool,
    /// The current conversation's tool calls, what the model wrote and how the last turn
    /// failed, for the evaluation.
    pub(super) calls: Vec<fashioncraft::agent_eval::Call>,
    pub(super) replies: Vec<String>,
    pub(super) failure: Option<String>,
    /// FASHIONCRAFT_ASSISTANT_EVAL's run, when it was asked for.
    pub(super) eval: super::assistant_eval::EvalState,
    /// Files waiting to go with the next message.
    pub(super) pending: Vec<Attachment>,
    /// Every file sent in this conversation, which open_attachment can open.
    pub(super) sent: Vec<Attachment>,
    /// Thumbnails of attached pictures, by attachment name.
    thumbs: std::collections::HashMap<String, egui::TextureHandle>,
    /// Why the last attach or paste found nothing, shown under the chips.
    attach_note: Option<String>,
    /// A text paste came since the paste key was last let go (see [`paste_asked`]).
    text_pasted: bool,
    /// What this conversation has used so far (kept in memory only).
    usage: Totals,
    /// The project as it was before each message of the person's, by the message's place
    /// in the chat: "Back to before this message" puts it back.
    restore_points: std::collections::BTreeMap<usize, FittingProject>,
    /// A note for the model with the next message (the project was put back).
    pending_note: Option<String>,
    /// The selection whose "This piece" chip the person took off the message: it comes back
    /// when the selection changes.
    piece_dismissed: Vec<String>,
    /// The next message, written while the assistant works: it goes when the turn ends.
    queued: Option<String>,
    /// Where to answer the step that asks first while its card waits, and since when (the
    /// wait does not count in the step's time).
    asking: Option<mpsc::Sender<bool>>,
    asked_at: Option<std::time::Instant>,
    /// When each message of the person's was sent and when its turn ended, by the message's
    /// place in the chat: the steps' line says how long the turn took.
    turn_times: std::collections::BTreeMap<usize, (std::time::Instant, Option<std::time::Instant>)>,
    /// The model the last message went to (with Automatic, the one picked for it).
    last_model: String,
    /// The project notes being edited in the new chat, one per line.
    notes_edit: Option<String>,
    /// Settings › the section last chosen, and one to scroll to.
    settings_section: usize,
    settings_jump: Option<usize>,
    /// Kinds of step allowed without asking, by project file ("" before it is saved), for
    /// this session ("Always in this project").
    always: std::collections::HashSet<(String, Kind)>,
    /// This conversation's log in the session folder (assistant-logs/), once it has begun.
    log: Option<PathBuf>,
}

/// A conversation's usage, added up from each request's report.
#[derive(Default)]
struct Totals {
    input: u64,
    cached: u64,
    output: u64,
    /// Money where it is known for every request.
    cost: f64,
    priced: bool,
    /// The plan limit, as the provider last reported it.
    limit: Option<fashioncraft::assistant::Limit>,
    /// The last request's input against the model's context window.
    context: Option<(u64, u64)>,
}

impl Totals {
    fn add(&mut self, u: &fashioncraft::assistant::Usage) {
        let first = self.input + self.output == 0;
        self.input += u.input;
        self.cached += u.cached;
        self.output += u.output;
        match u.cost_usd {
            Some(c) if first || self.priced => {
                self.cost += c;
                self.priced = true;
            }
            _ => self.priced = false,
        }
        if u.limit.is_some() {
            self.limit = u.limit.clone();
        }
        if let Some(window) = u.context_window {
            self.context = Some((u.input, window));
        }
    }
}

impl Default for AssistantUi {
    fn default() -> Self {
        Self {
            open: false,
            input: String::new(),
            entries: Vec::new(),
            conversation: Arc::new(Mutex::new(Conversation::new(Provider::Anthropic))),
            worker: None,
            key: None,
            key_input: String::new(),
            key_message: None,
            show_connection: false,
            test_message_checked: false,
            calls: Vec::new(),
            replies: Vec::new(),
            failure: None,
            eval: Default::default(),
            pending: Vec::new(),
            sent: Vec::new(),
            thumbs: Default::default(),
            attach_note: None,
            text_pasted: false,
            usage: Totals::default(),
            restore_points: Default::default(),
            pending_note: None,
            piece_dismissed: Vec::new(),
            queued: None,
            asking: None,
            asked_at: None,
            turn_times: Default::default(),
            last_model: String::new(),
            notes_edit: None,
            settings_section: 0,
            settings_jump: None,
            always: Default::default(),
            log: None,
        }
    }
}

enum Entry {
    You(String),
    /// The files sent with the next message, by name.
    Attached(Vec<String>),
    /// The pieces the next message is about (its "This piece" chip), by name.
    About(Vec<String>),
    Model(String),
    Tool {
        name: String,
        detail: String,
        /// The call's arguments (a plan's steps).
        arguments: Value,
        /// None while it runs.
        outcome: Option<(bool, String)>,
        pictures: Vec<egui::TextureHandle>,
        started: std::time::Instant,
        /// How long it took, once it ended.
        seconds: Option<f32>,
        /// The pieces' names by id when a check ended, so its card reads the same after the
        /// project changes or is put back.
        names: Vec<(String, String)>,
    },
    Notice(String),
    Problem(String),
    /// Paused for a review after this many steps; Continue resumes.
    Paused(usize),
    /// The job is getting long (see [`Event::LongJob`]); `answered` once the person chose.
    LongJob {
        steps: usize,
        minutes: f64,
        unsimulated: usize,
        answered: bool,
    },
    /// A step that asked first (Settings › Permissions), and what the person said: none while
    /// it waits.
    Asked {
        kind: Kind,
        /// The file it writes, or the step's details.
        detail: String,
        answer: Option<Answer>,
    },
}

/// What the person said to a step that asked first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Allowed,
    /// Allowed, and this kind of step no longer asks in this project.
    Always,
    Refused,
}

/// The kinds of step Settings › Permissions sets apart. Looking (summaries, measures, the plan)
/// never asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Look,
    Edit,
    Simulate,
    Read,
    Save,
    Export,
}

impl Kind {
    /// What a call to `tool` with `arguments` does. A tool that only reads with some actions
    /// and changes the project with others is judged by its action.
    fn of(tool: &str, arguments: &Value) -> Self {
        match tool {
            "scene_summary" | "piece_detail" | "size_chart" | "command_list" | "measure"
            | "guide" | "more_tools" | "plan" | "select" => Kind::Look,
            // Listing is looking; adding, removing or a tolerance changes the size chart.
            "points_of_measure"
                if arguments
                    .get("action")
                    .and_then(Value::as_str)
                    .is_none_or(|a| a == "list") =>
            {
                Kind::Look
            }
            "simulate" | "screenshot" | "camera" | "check_garment" => Kind::Simulate,
            "open_attachment" => Kind::Read,
            "save_project" => Kind::Save,
            "export_garment" | "render" => Kind::Export,
            _ => Kind::Edit,
        }
    }

    fn permission(self, p: &super::settings::Permissions) -> super::settings::Permission {
        match self {
            Kind::Look => super::settings::Permission::Free,
            Kind::Edit => p.edit,
            Kind::Simulate => p.simulate,
            Kind::Read => p.read,
            Kind::Save => p.save,
            Kind::Export => p.export,
        }
    }

    /// What the card asking for it says.
    fn asking(self) -> &'static str {
        match self {
            Kind::Look | Kind::Edit => "Change the project",
            Kind::Simulate => "Simulate or take a picture",
            Kind::Read => "Open what you attached",
            Kind::Save => "Save the project on your computer",
            Kind::Export => "Save a file on your computer",
        }
    }
}

/// What a message of only files says: "Look at the attached files." in the language of the
/// person's `earlier` messages in this chat, when their words tell it, else in the window's.
/// FashionCraft's own default words in earlier messages tell nothing.
fn files_only_text(earlier: &[&str], window: i18n::Language) -> &'static str {
    const LOOK: &str = "Look at the attached files.";
    let defaults = i18n::Language::ALL.map(|l| i18n::tr(l, LOOK));
    let theirs: Vec<&str> = earlier
        .iter()
        .copied()
        .filter(|said| !defaults.contains(said))
        .collect();
    let language = match fashioncraft::agent_eval::language_of(&theirs.join("\n")) {
        Some("es") => i18n::Language::Spanish,
        Some(_) => i18n::Language::English,
        None => window,
    };
    i18n::tr(language, LOOK)
}

/// The file a step that leaves the project writes, as the card shows it; else its details.
fn asked_detail(tool: &str, arguments: &Value) -> Option<String> {
    let name = arguments["name"].as_str().unwrap_or("");
    let format = arguments["format"].as_str().unwrap_or("obj");
    let dot_format = format!(".{format}");
    let export_stem = fashioncraft::agent::strip_case_insensitive_suffix(name, &dot_format);
    let file = match tool {
        // The name the tool will write: `.json`, or `.fcraft` when asked for an archive.
        "save_project" => {
            fashioncraft::agent::project_copy_path(std::path::Path::new(""), name, true)
                .ok()?
                .display()
                .to_string()
        }
        "export_garment" => format!("{export_stem}.{format}"),
        "render" => format!("{name}.png"),
        _ => return None,
    };
    let dir = fashioncraft::agent::documents_dir();
    let shown = std::env::var_os("HOME")
        .and_then(|home| {
            dir.strip_prefix(home)
                .ok()
                .map(|d| std::path::Path::new("~").join(d))
        })
        .unwrap_or(dir);
    let replaces = if tool == "save_project" && arguments["overwrite"] == true {
        " (replaces a file of that name)"
    } else {
        ""
    };
    Some(format!("{}{replaces}", shown.join(file).display()))
}

/// A click in the chat that needs the window: a step's permission, or the review pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Permission(Answer),
    Continue,
    BackBeforePause,
    /// On a long job: ask for a simpler way (true), or let it go on (false).
    Simpler(bool),
}

const CHOICE: &str = "assistant.choice";

/// A request picked in the new chat; with `photo`, a picture is attached first.
struct Suggestion {
    text: String,
    photo: bool,
}

struct Worker {
    stop: Arc<AtomicBool>,
    updates: mpsc::Receiver<Update>,
}

enum Update {
    Event(Event),
    /// A step that asks first: true on `answer` runs it.
    Permission {
        tool: String,
        arguments: Value,
        answer: mpsc::Sender<bool>,
    },
    Done(Result<(), String>),
}

/// HTTPS with rustls and Mozilla's roots; a slow model gets ten minutes.
struct Http(ureq::Agent);

impl Http {
    fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .build();
        Self(config.into())
    }
}

impl Transport for Http {
    fn post(
        &mut self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
    ) -> Result<Value, String> {
        let mut request = self.0.post(url);
        for (name, value) in headers {
            request = request.header(*name, value.as_str());
        }
        let mut response = request.send_json(body).map_err(|e| match e {
            ureq::Error::Timeout(_) => "The model took too long to answer".to_owned(),
            e => format!("Could not reach {url}: {e}. Check the connection and the address."),
        })?;
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(&text).map_err(|_| {
            let start: String = text.chars().take(200).collect();
            format!("HTTP {status}: {start}")
        })?;
        if (200..300).contains(&status) {
            Ok(value)
        } else {
            Err(describe_error(status, &value))
        }
    }
}

/// Runs one tool on the window's queue and waits for it.
fn run_in_window(
    sender: &mpsc::Sender<Job>,
    ctx: &egui::Context,
    name: &str,
    arguments: &Value,
) -> ToolResult {
    let (reply, answer) = mpsc::channel();
    let state = Arc::new(AtomicU8::new(QUEUED));
    let job = Job {
        name: name.to_owned(),
        arguments: arguments.clone(),
        reply,
        from: "Assistant",
        state: state.clone(),
    };
    if sender.send(job).is_err() {
        return ToolResult::error("FashionCraft is closing");
    }
    ctx.request_repaint();
    wait_for(&state, &answer)
}

/// What a tool does, for the transcript.
fn tool_label(name: &str) -> &'static str {
    match name {
        "scene_summary" => "Reading the scene",
        "command_list" => "Looking up commands",
        "command_run" => "Running a command",
        "draft_garment" => "Drafting a pattern",
        "garment_spec" => "Building from a description",
        "set_fabric" => "Changing the fabric",
        "set_color" => "Changing the colour",
        "simulate" => "Simulating",
        "screenshot" => "Looking at the 3D view",
        "save_project" => "Saving the project",
        "export_garment" => "Exporting the garment",
        "piece_detail" => "Reading a piece",
        "select" => "Selecting",
        "create_piece" => "Creating a piece",
        "move_points" => "Moving points",
        "set_segment_length" => "Setting a length",
        "add_point" => "Adding a point",
        "add_dart" => "Adding a dart",
        "add_pleats" => "Adding pleats",
        "piece_edit" => "Editing a piece",
        "sew" => "Sewing segments",
        "seam_edit" => "Editing a seam",
        "place_piece" => "Placing a piece on the body",
        "set_fabric_parameters" => "Setting fabric parameters",
        "set_avatar" => "Changing the avatar",
        "set_pose" => "Posing the avatar",
        "grading" => "Grading sizes",
        "size_chart" => "Reading the size chart",
        "render" => "Rendering",
        "open_attachment" => "Opening an attached file",
        "check_garment" => "Checking the garment",
        "project_notes" => "Noting for the project",
        "camera" => "Turning the view",
        "set_sleeve" => "Setting a sleeve",
        "add_detail" => "Adding a detail",
        "add_buttons" => "Adding buttons",
        "add_trim" => "Laying a trim",
        "place_graphic" => "Placing a graphic",
        "attach_prop_3d" => "Attaching a 3D prop",
        "add_internal_line" => "Adding a line",
        "bend_segment" => "Bending a segment",
        "transform_piece" => "Moving a piece",
        "measure" => "Measuring",
        "guide" => "Reading the guide",
        "more_tools" => "Looking up tools",
        "edit" => "Editing the pattern",
        _ => "Using a tool",
    }
}

/// A step's arguments as the folded steps show them: the values, not the JSON
/// ({"kind":"shirt"} is "shirt", {"seconds":8.0} "8", lists joined with commas).
fn step_detail(
    arguments: &Value,
    lang: i18n::Language,
    piece: &dyn Fn(&str) -> Option<String>,
) -> String {
    let tr = |text| i18n::tr(lang, text);
    let number = |x: f64| {
        let text = format!("{}", (x * 100.).round() / 100.);
        if lang == i18n::Language::Spanish {
            text.replace('.', ",")
        } else {
            text
        }
    };
    // A piece's id reads as its name; a seam side as the piece and its segment.
    let named = |v: &Value| -> Option<String> {
        match v {
            Value::String(id) => Some(piece(id).unwrap_or_else(|| id.clone())),
            Value::Object(o) => {
                let p = o.get("piece")?.as_str()?;
                let name = piece(p).unwrap_or_else(|| p.to_owned());
                Some(match o.get("segment").and_then(Value::as_str) {
                    Some(segment) => format!("{name} {segment}"),
                    None => name,
                })
            }
            _ => None,
        }
    };
    let Value::Object(fields) = arguments else {
        return String::new();
    };
    // What the step is about first: the kind, the fabric, the piece.
    const FIRST: &[&str] = &["kind", "preset", "name", "piece", "pieces", "operation"];
    let mut keys: Vec<&String> = fields.keys().collect();
    keys.sort_by_key(|k| FIRST.iter().position(|f| f == k).unwrap_or(FIRST.len()));
    // Switches that say how rather than what.
    const QUIET: &[&str] = &[
        "make",
        "full",
        "lists",
        "details",
        "frame",
        "screenshot",
        "clear",
        "reset",
        "list",
        "include_interactive",
        "ease",
        "wrap",
        "space",
        "done",
        "start",
    ];
    keys.into_iter()
        .filter(|k| !QUIET.contains(&k.as_str()))
        .filter_map(|key| {
            let v = &fields[key];
            let text = match (key.as_str(), v) {
                ("from_avatar", Value::Bool(true)) => tr("to the avatar's measurements").to_owned(),
                (_, Value::Bool(_) | Value::Null) => return None,
                ("rgb" | "color" | "colour", Value::Array(c)) if c.len() == 3 => {
                    let c: Vec<u8> = c.iter().map(|x| x.as_f64().unwrap_or(0.) as u8).collect();
                    tr(colour_name([c[0], c[1], c[2]])).to_owned()
                }
                ("preset", Value::String(id)) => fashioncraft::fabrics::PRESETS
                    .iter()
                    .find(|p| p.id == id)
                    .map_or_else(|| id.clone(), |p| tr(p.name).to_owned()),
                ("kind", Value::String(kind)) => match kind.as_str() {
                    "tshirt" => tr("a T-shirt").to_owned(),
                    "shirt" => tr("a shirt").to_owned(),
                    "dress" => tr("a dress").to_owned(),
                    "skirt" => tr("a skirt").to_owned(),
                    "trousers" => tr("trousers").to_owned(),
                    other => other.to_owned(),
                },
                ("piece" | "pieces" | "a" | "b", _) => match v {
                    Value::Array(items) => items
                        .iter()
                        .filter_map(named)
                        .collect::<Vec<_>>()
                        .join(", "),
                    other => named(other)?,
                },
                (_, Value::Number(n)) => {
                    let x = number(n.as_f64()?);
                    match key.as_str() {
                        k if k == "seconds" || k.ends_with("_seconds") => format!("{x} s"),
                        k if k.ends_with("_cm") => format!("{x} cm"),
                        k if k.ends_with("_degrees") => format!("{x}°"),
                        _ => x,
                    }
                }
                (_, Value::String(text)) => text.clone(),
                // Outlines and lists of numbers: how many, not each.
                (_, Value::Array(items)) if items.iter().all(Value::is_array) => {
                    format!("{} {}", items.len(), tr("points"))
                }
                (_, Value::Array(items)) if items.iter().all(Value::is_number) => {
                    let n: Vec<String> =
                        items.iter().filter_map(Value::as_f64).map(number).collect();
                    match key.as_str() {
                        k if k.ends_with("_cm") => format!("{} cm", n.join(" × ")),
                        _ => n.join(", "),
                    }
                }
                (_, Value::Array(items)) => items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_owned).or_else(|| named(i)))
                    .collect::<Vec<_>>()
                    .join(", "),
                (_, Value::Object(o)) if o.is_empty() => return None,
                (_, Value::Object(o)) => format!("{} {}", o.len(), tr("settings")),
            };
            (!text.is_empty()).then_some(text)
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A duration as the chat shows it: 9 s, 3 min 20 s, 1 h 05 min.
fn duration_text(seconds: f32) -> String {
    let s = seconds.max(0.).round() as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s % 3600 / 60),
    }
}

/// The nearest everyday name of a colour, as a pattern maker says it.
fn colour_name(rgb: [u8; 3]) -> &'static str {
    const NAMES: &[(&str, [u8; 3])] = &[
        ("white", [252, 252, 252]),
        ("ivory", [242, 234, 216]),
        ("cream", [238, 224, 190]),
        ("beige", [214, 196, 164]),
        ("camel", [193, 154, 107]),
        ("light grey", [200, 200, 202]),
        ("grey", [128, 128, 130]),
        ("charcoal", [60, 60, 64]),
        ("black", [18, 18, 20]),
        ("navy", [26, 38, 82]),
        ("blue", [40, 84, 180]),
        ("light blue", [150, 190, 230]),
        ("teal", [0, 120, 120]),
        ("green", [40, 130, 60]),
        ("olive", [110, 110, 50]),
        ("khaki", [180, 170, 120]),
        ("yellow", [240, 210, 60]),
        ("mustard", [200, 160, 40]),
        ("orange", [235, 130, 40]),
        ("red", [200, 30, 40]),
        ("burgundy", [118, 22, 42]),
        ("pink", [240, 162, 190]),
        ("fuchsia", [220, 40, 170]),
        ("purple", [110, 50, 140]),
        ("lilac", [190, 162, 210]),
        ("brown", [110, 70, 40]),
    ];
    // Weighted as the eye sees: green counts most, blue least.
    let distance = |c: [u8; 3]| {
        let d = |k: usize| (c[k] as f64 - rgb[k] as f64).powi(2);
        2. * d(0) + 4. * d(1) + 3. * d(2)
    };
    NAMES
        .iter()
        .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
        .map_or("colour", |(name, _)| name)
}

/// Markdown the transcript does not render, made readable: no emphasis marks or heading
/// hashes, bullets for list dashes.
fn tidy(text: &str) -> String {
    text.lines()
        .map(|line| {
            let line = line.replace("**", "").replace("__", "");
            let trimmed = line.trim_start();
            let indent = &line[..line.len() - trimmed.len()];
            if let Some(rest) = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
            {
                format!("{indent}• {rest}")
            } else if trimmed.starts_with('#') {
                trimmed.trim_start_matches('#').trim_start().to_owned()
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A picture from a tool, as a texture for the transcript.
fn picture(ctx: &egui::Context, base64: &str, name: String) -> Option<egui::TextureHandle> {
    let bytes = fashioncraft::agent::unbase64(base64)?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}

/// A name not yet used by `taken`: "photo.png", then "photo (2).png"…
fn unique_name(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|k| format!("{stem} ({k}){ext}"))
        .find(|n| !taken(n))
        .unwrap_or_default()
}

/// The main toolbar's Assistant button: Vicu and "Assistant" (Vicu alone when the window is
/// narrow), marked while the window is open; closed, a dot on Vicu's corner says it is
/// thinking or working (fuchsia) or waiting for an answer (amber).
fn toolbar_button(
    ui: &mut egui::Ui,
    label: &str,
    open: bool,
    state: AssistantState,
    compact: bool,
    tip: &str,
) -> egui::Response {
    let visuals = ui.visuals().clone();
    let accent = super::workspace::accent(&visuals);
    let font = egui::FontId::proportional(12.5);
    let galley = (!compact).then(|| {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), visuals.text_color())
    });
    let icon = 18.;
    let width = match &galley {
        Some(g) => 8. + icon + 6. + g.size().x + 10.,
        None => 28.,
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let (fill, stroke, ink) = if open {
            (
                accent.linear_multiply(0.24),
                egui::Stroke::new(1., accent),
                visuals.strong_text_color(),
            )
        } else {
            let fill = if response.hovered() {
                visuals.widgets.hovered.weak_bg_fill
            } else {
                Color32::TRANSPARENT
            };
            (
                fill,
                egui::Stroke::new(
                    1.,
                    visuals
                        .widgets
                        .noninteractive
                        .fg_stroke
                        .color
                        .gamma_multiply(0.35),
                ),
                visuals.text_color(),
            )
        };
        painter.rect(rect, 3., fill, stroke, egui::StrokeKind::Inside);
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(
                if compact {
                    rect.center().x
                } else {
                    rect.left() + 8. + icon / 2.
                },
                rect.center().y,
            ),
            egui::vec2(icon, icon),
        );
        if let Some(g) = galley {
            let at = egui::pos2(icon_rect.right() + 6., rect.center().y - g.size().y / 2.);
            painter.galley_with_override_text_color(at, g, ink);
        }
        vicu::paint_toolbar_icon(ui, icon_rect, state, open, visuals.panel_fill);
    }
    response.on_hover_text(tip)
}

impl Atelier {
    /// Put a file with the next message.
    pub(super) fn assistant_attach(&mut self, mut attachment: Attachment) {
        let a = &self.assistant;
        attachment.name = unique_name(&attachment.name, &|n| {
            a.pending.iter().chain(&a.sent).any(|x| x.name == n)
        });
        self.assistant.attach_note = None;
        self.assistant.pending.push(attachment);
    }

    fn assistant_attach_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            self.assistant_attach(attachments::from_path(&path));
        }
    }

    /// Attach the clipboard's files or picture; false when it holds neither. With `tell`, a
    /// clipboard that cannot be read says why under the chips (not after a text paste, which
    /// egui reads on its own).
    fn assistant_paste(&mut self, tell: bool) -> bool {
        // Under Wayland the desktop's own clipboard first: arboard reaches it only through
        // XWayland, which may not carry pictures (wl-paste comes with wl-clipboard).
        let wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        if wayland && let Some(clip) = clip_by_command(true, &mut run_clipboard_tool) {
            return self.assistant_attach_clip(clip);
        }
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(clipboard) => clipboard,
            Err(e) => {
                if cfg!(target_os = "linux")
                    && let Some(clip) = clip_by_command(wayland, &mut run_clipboard_tool)
                {
                    return self.assistant_attach_clip(clip);
                }
                if tell {
                    self.assistant.attach_note =
                        Some(i18n::trf!("The clipboard could not be read: {e}", e = e));
                }
                return false;
            }
        };
        if let Ok(files) = clipboard.get().file_list()
            && !files.is_empty()
        {
            self.assistant_attach_paths(files);
            return true;
        }
        match clipboard.get_image() {
            Ok(image) => {
                match attachments::from_rgba(
                    "pasted.png",
                    image.width as u32,
                    image.height as u32,
                    image.bytes.into_owned(),
                ) {
                    Ok(a) => self.assistant_attach(a),
                    Err(e) => self.assistant.attach_note = Some(e),
                }
                return true;
            }
            // Text only (it pastes as text) or nothing.
            Err(arboard::Error::ContentNotAvailable) => {}
            Err(e) => {
                if tell {
                    self.assistant.attach_note = Some(i18n::trf!(
                        "The picture on the clipboard could not be read: {e}",
                        e = e
                    ))
                }
            }
        }
        // X11 without a picture arboard could read: xclip, when it is there.
        if cfg!(target_os = "linux")
            && !wayland
            && let Some(clip) = clip_by_command(false, &mut run_clipboard_tool)
        {
            return self.assistant_attach_clip(clip);
        }
        false
    }

    fn assistant_attach_clip(&mut self, clip: Clip) -> bool {
        match clip {
            Clip::Files(paths) => self.assistant_attach_paths(paths),
            Clip::Image(bytes) => {
                self.assistant_attach(attachments::from_bytes("pasted.png", &bytes))
            }
        }
        true
    }

    /// Files dropped on the window, a paste into the message and the thumbnails of what is
    /// attached, before the window is drawn: a paste of files or a picture must not also put
    /// the clipboard's text (a file's name) into the message.
    fn assistant_take_files(&mut self, ctx: &egui::Context, input_id: egui::Id, paste_key: bool) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            self.assistant_attach(attachments::from_path(file.path()));
        }
        let asked = ctx.input(|i| {
            paste_asked(
                &i.events,
                &mut self.assistant.text_pasted,
                cfg!(target_os = "macos"),
            )
        });
        let text_came = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        // ⌘V / Ctrl+V attaches a picture or files wherever the focus is while this window is
        // open: nothing else takes them. Text still pastes as text, and a text paste into
        // another field (a piece's name, say) is left to that field.
        let other_field = text_came && ctx.memory(|m| m.focused().is_some_and(|id| id != input_id));
        if !other_field && (paste_key || asked) && self.assistant_paste(!text_came) {
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Paste(_))));
        }
        for a in self.assistant.pending.iter().chain(&self.assistant.sent) {
            if !self.assistant.thumbs.contains_key(&a.name)
                && let Some(texture) = a
                    .picture()
                    .and_then(|png| picture(ctx, png, format!("attachment-{}", a.name)))
            {
                self.assistant.thumbs.insert(a.name.clone(), texture);
            }
        }
    }

    /// The files waiting to be sent, each with its picture or kind and a button to take it off.
    fn assistant_chips(&mut self, ui: &mut egui::Ui) {
        let lang = self.prefs.language;
        let mut remove = None;
        // One row of fixed height that scrolls sideways: attachments never make the window
        // taller.
        egui::ScrollArea::horizontal()
            .id_salt("assistant.chips")
            .max_height(CHIPS_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (k, a) in self.assistant.pending.iter().enumerate() {
                        let unreadable =
                            matches!(a.payload, attachments::Payload::Unreadable { .. });
                        egui::Frame::new()
                            .fill(ui.visuals().widgets.inactive.bg_fill)
                            .corner_radius(6.)
                            .inner_margin(egui::Margin::symmetric(6, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if let Some(texture) = self.assistant.thumbs.get(&a.name) {
                                        ui.add(
                                            egui::Image::new(texture)
                                                .max_height(28.)
                                                .max_width(40.),
                                        );
                                    }
                                    let name: String = a.name.chars().take(28).collect();
                                    let text = egui::RichText::new(name).small();
                                    let label = ui.label(if unreadable {
                                        text.color(ui.visuals().warn_fg_color)
                                    } else {
                                        text
                                    });
                                    label.on_hover_text(a.describe());
                                    if ui
                                        .small_button("×")
                                        .on_hover_text(i18n::tr(lang, "Remove"))
                                        .clicked()
                                    {
                                        remove = Some(k);
                                    }
                                });
                            });
                    }
                })
            });
        if let Some(k) = remove {
            let gone = self.assistant.pending.remove(k);
            self.assistant.thumbs.remove(&gone.name);
        }
    }

    /// The selected pieces as (id, name), for the "This piece" chip on the next message;
    /// none once the person took the chip off, until the selection changes.
    fn assistant_chip_pieces(&mut self) -> Vec<(String, String)> {
        let ids = self.selected_panels();
        if ids != self.assistant.piece_dismissed {
            self.assistant.piece_dismissed.clear();
        }
        if ids.is_empty() || !self.assistant.piece_dismissed.is_empty() {
            return Vec::new();
        }
        // In the project's order, as the Object Browser lists them.
        self.project
            .template
            .panels
            .iter()
            .filter(|p| ids.contains(&p.id))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect()
    }

    /// A step's details as the chat shows them: pieces by name, fabrics and colours by name,
    /// in the window's language.
    fn assistant_step_detail(&self, arguments: &Value) -> String {
        let template = &self.project.template;
        let name = |id: &str| {
            template
                .panels
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.name.clone())
        };
        step_detail(arguments, self.prefs.language, &name)
    }

    /// The spend cap in US dollars, when one is set and the provider bills an API key whose
    /// cost FashionCraft knows.
    fn assistant_spend_cap(&self) -> Option<f64> {
        let cap = self.prefs.ai.spend_cap_usd;
        (cap > 0. && self.assistant_provider().needs_key() && self.assistant.usage.priced)
            .then_some(cap)
    }

    /// Automatic's small and large models: the ones chosen in Settings, else the provider's
    /// smallest and middle suggestions.
    fn assistant_auto_models(&self, suggested: &[&str]) -> (String, String) {
        let pick = |chosen: &str, fallback: &str| {
            if suggested.contains(&chosen) {
                chosen.to_owned()
            } else {
                fallback.to_owned()
            }
        };
        let small = suggested.last().copied().unwrap_or("");
        let large = suggested
            .get(1)
            .or(suggested.first())
            .copied()
            .unwrap_or("");
        (
            pick(&self.prefs.ai.model_small, small),
            pick(&self.prefs.ai.model_large, large),
        )
    }

    fn assistant_provider(&self) -> Provider {
        Provider::from_id(&self.prefs.ai.provider).unwrap_or(Provider::Anthropic)
    }

    /// The key for the chosen provider, looked up once per provider.
    fn assistant_key(&mut self) -> (String, Source) {
        let provider = self.assistant_provider();
        match &self.assistant.key {
            Some((p, key, source)) if *p == provider => (key.clone(), source.clone()),
            _ => {
                let (key, source) = assistant_keys::find(provider);
                self.assistant.key = Some((provider, key.clone(), source.clone()));
                (key, source)
            }
        }
    }

    fn assistant_settings(&mut self) -> Settings {
        let (api_key, _) = self.assistant_key();
        Settings {
            provider: self.assistant_provider(),
            model: self.prefs.ai.model.clone(),
            base_url: self.prefs.ai.base_url.clone(),
            api_key,
            pause_every: self.prefs.ai.pause_every,
        }
    }

    /// Takes what the turn's thread reported.
    fn assistant_updates(&mut self, ctx: &egui::Context) {
        let Some(worker) = &self.assistant.worker else {
            return;
        };
        // One pass over the channel: a check for a finished thread must not take a message.
        let mut updates = Vec::new();
        let ended = loop {
            match worker.updates.try_recv() {
                Ok(update) => updates.push(update),
                Err(mpsc::TryRecvError::Empty) => break false,
                Err(mpsc::TryRecvError::Disconnected) => break true,
            }
        };
        for update in &updates {
            self.assistant_log_update(update);
        }
        let ended_now = ended || updates.iter().any(|u| matches!(u, Update::Done(_)));
        for update in updates {
            match update {
                Update::Event(Event::Text(text)) => {
                    self.assistant.replies.push(text.clone());
                    self.assistant.entries.push(Entry::Model(tidy(&text)))
                }
                Update::Event(Event::Notice(text)) => {
                    self.assistant.entries.push(Entry::Notice(text))
                }
                Update::Event(Event::LongJob {
                    steps,
                    minutes,
                    unsimulated,
                }) => {
                    // An earlier card that was not answered gives way to this one.
                    for e in &mut self.assistant.entries {
                        if let Entry::LongJob { answered, .. } = e {
                            *answered = true;
                        }
                    }
                    self.assistant.entries.push(Entry::LongJob {
                        steps,
                        minutes,
                        unsimulated,
                        answered: false,
                    });
                }
                Update::Event(Event::Retrying { attempt, of, error }) => {
                    let lang = self.prefs.language;
                    self.assistant.entries.push(Entry::Notice(format!(
                        "{} ({attempt}/{of}): {error}",
                        i18n::tr(lang, "The connection failed; trying again")
                    )));
                }
                Update::Event(Event::Paused { steps }) => {
                    self.assistant.entries.push(Entry::Paused(steps))
                }
                Update::Event(Event::Usage(usage)) => {
                    self.assistant.usage.add(&usage);
                    if let Some(cap) = self.assistant_spend_cap()
                        && self.assistant.usage.cost >= cap
                        && let Some(worker) = &self.assistant.worker
                        && !worker.stop.swap(true, Ordering::Relaxed)
                    {
                        self.assistant.entries.push(Entry::Notice(format!(
                            "{} (${cap:.2}): {}",
                            i18n::tr(self.prefs.language, "Spend cap reached"),
                            i18n::tr(self.prefs.language, "it stops after this step.")
                        )));
                    }
                }
                Update::Event(Event::Answered { .. } | Event::Log(_)) => {}
                Update::Event(Event::ToolStarted { name, arguments }) => {
                    self.assistant.calls.push(fashioncraft::agent_eval::Call {
                        name: name.clone(),
                        arguments: arguments.clone(),
                        is_error: false,
                    });
                    let mut detail = self.assistant_step_detail(&arguments);
                    if detail.chars().count() > 90 {
                        detail = detail.chars().take(89).collect::<String>() + "…";
                    }
                    self.assistant.entries.push(Entry::Tool {
                        name,
                        detail,
                        arguments,
                        outcome: None,
                        pictures: Vec::new(),
                        started: std::time::Instant::now(),
                        seconds: None,
                        names: Vec::new(),
                    });
                }
                Update::Event(Event::ToolFinished {
                    name,
                    text,
                    images,
                    is_error,
                }) => {
                    if let Some(call) = self.assistant.calls.last_mut()
                        && call.name == name
                    {
                        call.is_error = is_error;
                    }
                    let count = self.assistant.entries.len();
                    let shown: Vec<egui::TextureHandle> = images
                        .iter()
                        .enumerate()
                        .filter_map(|(i, data)| {
                            picture(ctx, data, format!("assistant-{count}-{i}"))
                        })
                        .collect();
                    let template = &self.project.template;
                    if let Some(Entry::Tool {
                        name: began,
                        outcome,
                        pictures,
                        started,
                        seconds,
                        names,
                        ..
                    }) = self.assistant.entries.last_mut()
                        && *began == name
                        && outcome.is_none()
                    {
                        *outcome = Some((is_error, text));
                        *pictures = shown;
                        *seconds = Some(started.elapsed().as_secs_f32());
                        if name == "check_garment" {
                            *names = template
                                .panels
                                .iter()
                                .map(|p| (p.id.clone(), p.name.clone()))
                                .collect();
                        }
                    }
                }
                Update::Permission {
                    tool,
                    arguments,
                    answer,
                } => {
                    let kind = Kind::of(&tool, &arguments);
                    if self.assistant_eval_running()
                        || self
                            .assistant
                            .always
                            .contains(&(self.assistant_project_key(), kind))
                    {
                        let _ = answer.send(true);
                    } else {
                        self.assistant.entries.push(Entry::Asked {
                            kind,
                            detail: asked_detail(&tool, &arguments)
                                .unwrap_or_else(|| self.assistant_step_detail(&arguments)),
                            answer: None,
                        });
                        self.assistant.asking = Some(answer);
                        self.assistant.asked_at = Some(std::time::Instant::now());
                        // The window may be closed: the toolbar's dot turns amber.
                        ctx.request_repaint();
                    }
                }
                Update::Done(result) => {
                    if let Err(e) = result {
                        self.assistant.failure = Some(e.clone());
                        // The words FashionCraft adds, in the window's language.
                        let lang = self.prefs.language;
                        let shown = match e.strip_prefix(fashioncraft::assistant::UNREACHABLE) {
                            Some(rest) => {
                                let (what, _) = rest
                                    .split_once(". Check the connection")
                                    .unwrap_or((rest, ""));
                                format!(
                                    "{} {}. {}",
                                    i18n::tr(lang, fashioncraft::assistant::UNREACHABLE),
                                    what.trim(),
                                    i18n::tr(
                                        lang,
                                        "Check the connection, then write \"continue\" to go on from here."
                                    )
                                )
                            }
                            None => e,
                        };
                        self.assistant.entries.push(Entry::Problem(shown));
                    }
                    self.assistant.worker = None;
                    if let Some((_, (_, end))) = self.assistant.turn_times.iter_mut().next_back() {
                        end.get_or_insert_with(std::time::Instant::now);
                    }
                }
            }
        }
        // A thread that ended without a word (it panicked) frees the window too.
        if ended && self.assistant.worker.take().is_some() {
            self.assistant.entries.push(Entry::Problem(
                i18n::tr(self.prefs.language, "The assistant stopped unexpectedly.").into(),
            ));
        }
        if ended_now && self.assistant.worker.is_none() {
            self.assistant_answer_asked(Answer::Refused);
            // The selection the assistant leaves is not the person's: no chip for it.
            self.assistant.piece_dismissed = self.selected_panels();
        }
        // The message written while it worked goes now; after a failure it goes back into the
        // box instead, so it is not lost.
        if self.assistant.worker.is_none()
            && let Some(next) = self.assistant.queued.take()
        {
            let failed = matches!(self.assistant.entries.last(), Some(Entry::Problem(_)));
            let typed = std::mem::replace(&mut self.assistant.input, next.clone());
            if !failed {
                self.assistant_send(ctx);
            }
            self.assistant.input = if self.assistant.worker.is_some() {
                typed
            } else if typed.trim().is_empty() {
                next
            } else {
                format!("{next}\n{typed}")
            };
        }
    }

    /// Start a new conversation, forgetting the transcript.
    pub(super) fn assistant_new_conversation(&mut self) {
        let provider = self.assistant_provider();
        *self
            .assistant
            .conversation
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Conversation::new(provider);
        self.assistant.entries.clear();
        self.assistant.calls.clear();
        self.assistant.replies.clear();
        self.assistant.failure = None;
        self.assistant.sent.clear();
        self.assistant.usage = Totals::default();
        self.assistant.restore_points.clear();
        self.assistant.turn_times.clear();
        self.assistant.pending_note = None;
        self.assistant.queued = None;
        self.assistant.log = None;
    }

    /// Puts the project back as it was before the message at `at` in the chat (an undo
    /// step, as opening a project is), says so, and tells the model with the next message.
    /// The chat before its first message: what this project holds, requests that fit it, and
    /// the notes kept with it. Returns the request picked.
    fn assistant_new_chat(&mut self, ui: &mut egui::Ui) -> Option<Suggestion> {
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let visuals = ui.visuals().clone();
        let template = &self.project.template;
        let pieces = template.panels.len();
        let name = self
            .document
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned());
        let words = |names: &[&str]| {
            let all = template.name.to_lowercase()
                + " "
                + &template
                    .panels
                    .iter()
                    .map(|p| p.name.to_lowercase())
                    .collect::<Vec<_>>()
                    .join(" ");
            names.iter().any(|w| all.contains(w))
        };
        let bottom = words(&["skirt", "falda"]);
        let trousers = words(&["trouser", "pant", "pantal"]);
        let top = words(&["shirt", "tee", "top", "blouse", "camis", "blusa"]);
        let graded = template.grading.is_some();
        let mut picked = None;
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 28,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                vicu::show(ui, 88., self.assistant_state()).on_hover_text("Vicu");
                ui.label(
                    egui::RichText::new(tr("What shall we do?"))
                        .size(22.)
                        .strong()
                        .color(visuals.strong_text_color()),
                );
                let holds = if pieces == 0 {
                    tr("there is no garment yet").to_owned()
                } else {
                    format!(
                        "{} {pieces} {}",
                        tr(if bottom {
                            "there is a skirt of"
                        } else if trousers {
                            "there are trousers of"
                        } else if top {
                            "there is a shirt of"
                        } else {
                            "there is a garment of"
                        }),
                        tr(if pieces == 1 { "piece" } else { "pieces" })
                    )
                };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let weak = |t: &str| {
                        egui::RichText::new(t.to_owned()).color(visuals.weak_text_color())
                    };
                    ui.label(weak(&format!("{} ", tr("In"))));
                    ui.label(name.as_deref().unwrap_or(tr("this project")));
                    ui.label(weak(&format!(
                        " {holds} {}. {}",
                        tr("on the avatar"),
                        tr("Ask for a change, a new garment or a check.")
                    )));
                });
                ui.add_space(12.);
                ui.label(
                    egui::RichText::new(tr("For this project"))
                        .size(11.5)
                        .strong()
                        .color(visuals.weak_text_color()),
                );
                use super::icons::Icon;
                let mut offers: Vec<(Icon, &str, bool)> = Vec::new();
                if pieces == 0 {
                    offers.push((Icon::Garment, "Draft a skirt for this avatar", false));
                    offers.push((Icon::Garment, "Draft a shirt for this avatar", false));
                    offers.push((Icon::Graphic, "Make a garment from a photo", true));
                    offers.push((Icon::Info, "What can you do here?", false));
                } else {
                    offers.push((
                        Icon::Garment,
                        if bottom {
                            "Make a shirt to go with this skirt"
                        } else if trousers {
                            "Make a shirt to go with these trousers"
                        } else if top {
                            "Make a skirt to go with this shirt"
                        } else {
                            "Make a garment to go with this one"
                        },
                        false,
                    ));
                    offers.push((Icon::Seam, "Check seams, strain and pressure", false));
                    offers.push(if !graded {
                        (Icon::Gradient, "Grade it to sizes S, M and L", false)
                    } else {
                        (Icon::Gradient, "Show me the size chart", false)
                    });
                    offers.push((Icon::Graphic, "Make it from a photo", true));
                }
                for (icon, text, photo) in offers {
                    if suggestion_button(ui, icon, tr(text)).clicked() {
                        picked = Some(Suggestion {
                            text: tr(text).to_owned(),
                            photo,
                        });
                    }
                }
                ui.add_space(10.);
                self.assistant_notes_block(ui);
            });
        picked
    }

    /// The notes kept with this project: listed, with Edit project notes, or being edited.
    fn assistant_notes_block(&mut self, ui: &mut egui::Ui) {
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let visuals = ui.visuals().clone();
        ui.label(
            egui::RichText::new(tr("Remembered for this project"))
                .size(11.5)
                .strong()
                .color(visuals.weak_text_color()),
        );
        if let Some(text) = &mut self.assistant.notes_edit {
            ui.add(
                egui::TextEdit::multiline(text)
                    .hint_text(tr("One note per line: who it is for, sizes, fabrics, the \
                         workshop's rules"))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            let (save, cancel) = ui
                .horizontal(|ui| {
                    (
                        card_button(ui, tr("Save notes"), true).clicked(),
                        card_button(ui, tr("Cancel"), false).clicked(),
                    )
                })
                .inner;
            if save {
                let notes: Vec<String> = text
                    .lines()
                    .map(|l| l.trim().trim_start_matches(['·', '-', '•']).trim())
                    .filter(|l| !l.is_empty())
                    .map(|l| l.chars().take(200).collect())
                    .collect();
                if notes != self.project.assistant_notes {
                    self.project.assistant_notes = notes;
                    self.document.dirty = true;
                }
            }
            if save || cancel {
                self.assistant.notes_edit = None;
            }
        } else {
            if self.project.assistant_notes.is_empty() {
                ui.label(
                    egui::RichText::new(tr(
                        "Nothing yet. What you or the assistant note here goes to every \
                         conversation about this project.",
                    ))
                    .size(12.)
                    .weak(),
                );
            }
            for note in &self.project.assistant_notes {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("·").weak());
                    ui.label(egui::RichText::new(note).size(12.5));
                });
            }
            if ui.link(tr("Edit project notes")).clicked() {
                self.assistant.notes_edit = Some(self.project.assistant_notes.join("\n"));
            }
        }
    }

    /// project_notes: adds or removes one of the notes kept with the project.
    pub(super) fn agent_project_notes(&mut self, args: &Value) -> Result<ToolResult, String> {
        let notes = &mut self.project.assistant_notes;
        if let Some(k) = args.get("remove").and_then(Value::as_u64) {
            let k = k as usize;
            if k == 0 || k > notes.len() {
                return Err(format!("There is no note {k}: there are {}", notes.len()));
            }
            notes.remove(k - 1);
            self.document.dirty = true;
        }
        if let Some(add) = args
            .get("add")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            if notes.len() >= 20 {
                return Err("A project keeps at most 20 notes: remove one first".into());
            }
            let add: String = add.chars().take(200).collect();
            if !notes.contains(&add) {
                notes.push(add);
                self.document.dirty = true;
            }
        }
        let numbered: Vec<String> = notes
            .iter()
            .enumerate()
            .map(|(k, n)| format!("{}. {n}", k + 1))
            .collect();
        Ok(ToolResult::json(&json!({ "notes": numbered })))
    }

    fn assistant_restore(&mut self, at: usize) {
        let lang = self.prefs.language;
        let Some(project) = self.assistant.restore_points.get(&at).cloned() else {
            return;
        };
        let said = match self.assistant.entries.get(at) {
            Some(Entry::You(text)) => text.chars().take(60).collect::<String>(),
            _ => String::new(),
        };
        if self.load(project) {
            self.assistant.entries.push(Entry::Notice(format!(
                "{} «{said}»",
                i18n::tr(lang, "Project put back to before")
            )));
            self.assistant.pending_note = Some(format!(
                "the person put the project back as it was before their message \"{said}\": \
                 what was done from then on is undone"
            ));
            self.status = i18n::tr(lang, "Project put back to before that message").into();
        }
    }

    /// Send `text` as if typed in the Assistant's box.
    pub(super) fn assistant_ask(&mut self, ctx: &egui::Context, text: &str) {
        self.assistant.open = true;
        self.assistant.input = text.to_owned();
        self.assistant_send(ctx);
    }

    fn assistant_send(&mut self, ctx: &egui::Context) {
        let mut text = self.assistant.input.trim().to_owned();
        if (text.is_empty() && self.assistant.pending.is_empty()) || self.assistant.worker.is_some()
        {
            return;
        }
        // Files without words: words in the person's language, as far as it can be told.
        let mut files_only = None;
        if text.is_empty() {
            let earlier: Vec<&str> = self
                .assistant
                .entries
                .iter()
                .filter_map(|e| match e {
                    Entry::You(said) => Some(said.as_str()),
                    _ => None,
                })
                .collect();
            text = files_only_text(&earlier, self.prefs.language).to_owned();
            files_only = (!earlier.is_empty()).then(|| {
                "the person sent files without words: answer in the language of their \
                 earlier messages"
                    .to_owned()
            });
        }
        let mut settings = self.assistant_settings();
        if let Some(missing) = settings.missing() {
            self.assistant.failure = Some(missing.clone());
            self.assistant.entries.push(Entry::Problem(missing));
            self.assistant.show_connection = true;
            return;
        }
        if let Some(cap) = self.assistant_spend_cap()
            && self.assistant.usage.cost >= cap
        {
            self.assistant.entries.push(Entry::Problem(format!(
                "{} (${cap:.2}). {}",
                i18n::tr(
                    self.prefs.language,
                    "This conversation reached its spend cap"
                ),
                i18n::tr(
                    self.prefs.language,
                    "Start a new chat, or raise the cap in Settings › Limits and usage."
                )
            )));
            return;
        }
        let first = {
            let mut conversation = self
                .assistant
                .conversation
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if conversation.provider() != settings.provider {
                if !conversation.is_empty() {
                    self.assistant.entries.push(Entry::Notice(i18n::trf!(
                        "A new conversation with {}.",
                        settings.provider.label()
                    )));
                }
                *conversation = Conversation::new(settings.provider);
            }
            conversation.is_empty()
        };
        // Automatic: the small model for simple steps, the large one for new garments and fixes.
        let suggested = settings.provider.suggested_models();
        if self.prefs.ai.model_auto && !suggested.is_empty() {
            let (small, large) = self.assistant_auto_models(suggested);
            let large_task =
                fashioncraft::assistant::large_task(&text, self.assistant.pending.len(), first);
            settings.model = if large_task { large } else { small };
        }
        self.assistant.last_model = settings.model().to_owned();
        // At a conversation's start: the person's own instructions and how they like pictures.
        let mut opening = Vec::new();
        let own = self.prefs.ai.instructions.trim();
        if first && !own.is_empty() {
            opening.push(format!(
                "the person's own instructions, for every conversation: \"{own}\""
            ));
        }
        let notes = &self.project.assistant_notes;
        if first && !notes.is_empty() {
            let numbered: Vec<String> = notes
                .iter()
                .enumerate()
                .map(|(k, n)| format!("{}. {n}", k + 1))
                .collect();
            opening.push(format!(
                "notes kept with this project (project_notes changes them): {}",
                numbered.join(" ")
            ));
        }
        if first && self.prefs.ai.picture_after_simulating {
            opening.push(
                "the person wants one picture of the garment after each simulation".to_owned(),
            );
        }
        // What the model knows of the scene, so a small request needs no scene_summary first.
        let note = self.agent_scene_note(ctx);
        let about = self.assistant_chip_pieces();
        let attached = std::mem::take(&mut self.assistant.pending);
        if !attached.is_empty() {
            self.assistant.entries.push(Entry::Attached(
                attached.iter().map(|a| a.name.clone()).collect(),
            ));
            self.assistant.sent.extend(attached.iter().cloned());
        }
        if !about.is_empty() {
            self.assistant.entries.push(Entry::About(
                about.iter().map(|(_, name)| name.clone()).collect(),
            ));
        }
        let at = self.assistant.entries.len();
        let before = self.snapshot_document();
        self.assistant.restore_points.insert(at, before);
        self.assistant
            .turn_times
            .insert(at, (std::time::Instant::now(), None));
        self.assistant.entries.push(Entry::You(text.clone()));
        self.assistant_log(json!({
            "you": text,
            "provider": settings.provider.id(),
            // The model asked for; empty for the provider's or CLI's default.
            "model": self.assistant.last_model,
            "attached": attached.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
            "scene_note": note,
        }));
        let about = (!about.is_empty()).then(|| {
            let pieces: Vec<String> = about
                .iter()
                .map(|(id, name)| format!("\"{name}\" ({id})"))
                .collect();
            format!(
                "this message is about the selected {} {}",
                if pieces.len() == 1 { "piece" } else { "pieces" },
                pieces.join(", ")
            )
        });
        let note = opening
            .into_iter()
            .map(Some)
            .chain([self.assistant.pending_note.take(), files_only, about, note])
            .flatten()
            .reduce(|a, b| format!("{a}; {b}"));
        if let Some(note) = &note {
            text = fashioncraft::assistant::with_note(&text, note);
        }
        self.assistant.input.clear();
        let (updates, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let permissions = self.prefs.ai.permissions.clone();
        let (conversation, sender, ctx, stopped) = (
            self.assistant.conversation.clone(),
            self.agent.sender(),
            ctx.clone(),
            stop.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("assistant".into())
            .spawn(move || {
                let mut transport: Box<dyn Transport> = match settings.provider {
                    Provider::CodexCli => Box::new(codex_cli::Cli(&stopped)),
                    Provider::ClaudeCli => Box::new(claude_cli::Cli(&stopped)),
                    Provider::GeminiCli => Box::new(gemini_cli::Cli(&stopped)),
                    Provider::AntigravityCli => Box::new(antigravity_cli::Cli(&stopped)),
                    _ => Box::new(Http::new()),
                };
                let mut conversation = conversation.lock().unwrap_or_else(|e| e.into_inner());
                let result = conversation.turn_with(
                    &settings,
                    &text,
                    &attached,
                    transport.as_mut(),
                    &mut |name, arguments| {
                        use super::settings::Permission;
                        let kind = Kind::of(name, arguments);
                        match kind.permission(&permissions) {
                            Permission::Free => run_in_window(&sender, &ctx, name, arguments),
                            Permission::Never => ToolResult::error(format!(
                                "Not allowed: the person set \"{}\" to Never in the Assistant's \
                                 Settings › Permissions. Do not try it another way; say what \
                                 you would have done.",
                                kind.asking()
                            )),
                            Permission::Ask => {
                                let (answer, said) = mpsc::channel();
                                let asked = updates.send(Update::Permission {
                                    tool: name.to_owned(),
                                    arguments: arguments.clone(),
                                    answer,
                                });
                                ctx.request_repaint();
                                // As long as the person takes, unless the turn is stopped.
                                let allowed = asked.is_ok()
                                    && loop {
                                        match said.recv_timeout(Duration::from_millis(200)) {
                                            Ok(yes) => break yes,
                                            Err(mpsc::RecvTimeoutError::Timeout)
                                                if !stopped.load(Ordering::Relaxed) => {}
                                            Err(_) => break false,
                                        }
                                    };
                                if allowed {
                                    run_in_window(&sender, &ctx, name, arguments)
                                } else {
                                    ToolResult::error(
                                        "The person did not allow this step: nothing was done. \
                                         Do not try it another way unless they ask.",
                                    )
                                }
                            }
                        }
                    },
                    &mut |event| {
                        let _ = updates.send(Update::Event(event));
                        ctx.request_repaint();
                    },
                    &|| stopped.load(Ordering::Relaxed),
                );
                let _ = updates.send(Update::Done(result));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.assistant.worker = Some(Worker {
                    stop,
                    updates: receiver,
                })
            }
            Err(e) => self.assistant.entries.push(Entry::Problem(e.to_string())),
        }
    }

    /// Provider, model, address and key, at the top of the window.
    fn assistant_connection(&mut self, ui: &mut egui::Ui) {
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let provider = self.assistant_provider();
        settings_row(ui, tr("Who answers"), |ui| {
            egui::ComboBox::from_id_salt("assistant.provider")
                .selected_text(provider.label())
                .width(ui.available_width().min(260.))
                .show_ui(ui, |ui| {
                    for p in Provider::ALL {
                        if ui.selectable_label(p == provider, p.label()).clicked() && p != provider
                        {
                            self.prefs.ai.provider = p.id().into();
                            self.prefs.ai.model.clear();
                            self.prefs.ai.model_small.clear();
                            self.prefs.ai.model_large.clear();
                            self.prefs.ai.base_url.clear();
                            self.assistant.key_message = None;
                        }
                    }
                });
        });
        let provider = self.assistant_provider();
        let missing = self.assistant_settings().missing();
        settings_row(ui, "", |ui| {
            let (colour, text) = match &missing {
                None => (
                    Color32::from_rgb(0x57, 0xab, 0x5a),
                    tr("Ready to use").to_owned(),
                ),
                Some(what) => (ui.visuals().warn_fg_color, what.clone()),
            };
            let (dot, _) = ui.allocate_exact_size(egui::vec2(7., 7.), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 3.5, colour);
            ui.add(egui::Label::new(egui::RichText::new(text).size(12.).weak()).wrap());
        });
        let suggested = provider.suggested_models();
        settings_row(ui, tr("Model"), |ui| {
            ui.vertical(|ui| {
                if !suggested.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.;
                        for (auto, label) in [(true, "Automatic"), (false, "Always the same")] {
                            if ui
                                .selectable_label(self.prefs.ai.model_auto == auto, tr(label))
                                .clicked()
                            {
                                self.prefs.ai.model_auto = auto;
                                self.prefs_dirty = true;
                            }
                        }
                    });
                }
                if self.prefs.ai.model_auto && !suggested.is_empty() {
                    let (small, large) = self.assistant_auto_models(suggested);
                    egui::Grid::new("assistant.auto_models")
                        .num_columns(2)
                        .spacing([10., 6.])
                        .show(ui, |ui| {
                            for (label, chosen, field) in [
                                ("Simple steps", small, 0),
                                ("New garments and fixes", large, 1),
                            ] {
                                ui.label(egui::RichText::new(tr(label)).size(12.).weak());
                                egui::ComboBox::from_id_salt(("assistant.auto_model", field))
                                    .selected_text(fashioncraft::assistant::model_name(&chosen))
                                    .show_ui(ui, |ui| {
                                        for id in suggested {
                                            if ui
                                                .selectable_label(
                                                    *id == chosen,
                                                    fashioncraft::assistant::model_name(id),
                                                )
                                                .clicked()
                                            {
                                                let slot = if field == 0 {
                                                    &mut self.prefs.ai.model_small
                                                } else {
                                                    &mut self.prefs.ai.model_large
                                                };
                                                *slot = (*id).to_owned();
                                                self.prefs_dirty = true;
                                            }
                                        }
                                    });
                                ui.end_row();
                            }
                        });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tr(
                                "Changing a colour does not need the large model; drawing a \
                                 garment does.",
                            ))
                            .size(11.5)
                            .weak(),
                        )
                        .wrap(),
                    );
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.prefs.ai.model)
                            .hint_text(provider.model_hint())
                            .desired_width(ui.available_width().min(260.)),
                    );
                }
            });
        });
        if provider == Provider::ClaudeCli {
            ui.small(tr(
                "Uses your Claude Code login. Messages and requested screenshots go to Claude.",
            ));
            return;
        }
        if provider == Provider::CodexCli {
            ui.small(tr("Uses the ChatGPT account signed in with codex login. Messages and requested screenshots go to OpenAI."));
            return;
        }
        if provider == Provider::GeminiCli {
            ui.small(tr(
                "Uses your Gemini CLI login. Messages and requested screenshots go to Google.",
            ));
            return;
        }
        if provider == Provider::AntigravityCli {
            ui.small(tr(
                "Uses your Antigravity CLI (agy) login. Messages and requested screenshots go to Google Antigravity.",
            ));
            return;
        }
        settings_row(ui, tr("Address"), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.prefs.ai.base_url)
                    .hint_text(provider.default_base_url())
                    .desired_width(ui.available_width().min(230.)),
            );
        });
        if provider.needs_key() {
            settings_row(ui, tr("API key"), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.assistant.key_input)
                        .password(true)
                        .hint_text(tr("paste a key to save it"))
                        .desired_width((ui.available_width() - 64.).clamp(80., 166.)),
                );
                if ui
                    .add_enabled(
                        !self.assistant.key_input.trim().is_empty(),
                        egui::Button::new(tr("Save")),
                    )
                    .on_disabled_hover_text(tr("Paste a key first"))
                    .clicked()
                {
                    self.assistant.key_message =
                        assistant_keys::save(provider, &self.assistant.key_input)
                            .err()
                            .map(|e| i18n::trf!("Could not save the key: {e}", e = e));
                    self.assistant.key_input.clear();
                    self.assistant.key = None;
                }
            });
        }
        if provider.needs_key() {
            let (_, source) = self.assistant_key();
            ui.horizontal(|ui| match source {
                Source::Saved => {
                    ui.small(tr(assistant_keys::SAVED_NOTE));
                    if ui.small_button(tr("Forget it")).clicked() {
                        self.assistant.key_message = assistant_keys::forget(provider)
                            .err()
                            .map(|e| i18n::trf!("Could not remove the key: {e}", e = e));
                        self.assistant.key = None;
                    }
                }
                Source::Environment(variable) => {
                    ui.small(format!("{} {variable}.", tr("Using the key in")));
                }
                Source::Missing => {
                    ui.small(tr("No key yet: create one in the provider's console."));
                }
            });
        }
        if let Some(message) = &self.assistant.key_message {
            ui.colored_label(
                ui.visuals().error_fg_color,
                egui::RichText::new(message).small(),
            );
        }
        ui.label(
            egui::RichText::new(tr(
                "Your messages, the scene's summary and screenshots go to this provider. A local \
                 model keeps them on this computer.",
            ))
            .small()
            .weak(),
        );
    }

    /// Settings › the Assistant's own window: Connection, own instructions, permissions, and
    /// limits and usage, with the sections at the left.
    fn assistant_settings_window(&mut self, ctx: &egui::Context) {
        if !self.assistant.show_connection {
            return;
        }
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let mut open = true;
        let before = self.prefs.ai.clone();
        let room = below_toolbar(ctx);
        let height = (room.height() - 60.).clamp(300., 680.);
        let sections = [
            "Connection",
            "Instructions",
            "Permissions",
            "Limits and usage",
        ];
        egui::Window::new(tr("Assistant settings"))
            .id(egui::Id::new("assistant.settings"))
            .open(&mut open)
            .collapsible(false)
            .constrain_to(room)
            .default_pos(egui::pos2(
                (room.right() - 1040.).max(room.left() + 20.),
                room.top() + 20.,
            ))
            .fixed_size([600., height])
            .resizable(false)
            .show(ctx, |ui| {
                let footer = 44.;
                let body = (height - footer).max(160.);
                ui.horizontal_top(|ui| {
                    // The sections, at the left.
                    ui.vertical(|ui| {
                        ui.set_width(140.);
                        ui.spacing_mut().item_spacing.y = 2.;
                        for (k, name) in sections.iter().enumerate() {
                            let chosen = self.assistant.settings_section == k;
                            let accent = super::workspace::accent(ui.visuals());
                            let (rect, response) =
                                ui.allocate_exact_size(egui::vec2(140., 30.), egui::Sense::click());
                            if chosen {
                                ui.painter()
                                    .rect_filled(rect, 3., accent.gamma_multiply(0.2));
                            } else if response.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    3.,
                                    ui.visuals().widgets.hovered.weak_bg_fill,
                                );
                            }
                            ui.painter().text(
                                egui::pos2(rect.left() + 10., rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                tr(name),
                                egui::FontId::proportional(12.5),
                                ui.visuals().text_color(),
                            );
                            if response.clicked() {
                                self.assistant.settings_section = k;
                                self.assistant.settings_jump = Some(k);
                            }
                        }
                    });
                    ui.separator();
                    let width = ui.available_width();
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, body),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("assistant.settings.scroll")
                                .max_height(body)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.set_width(width - 16.);
                                    ui.spacing_mut().item_spacing.y = 10.;
                                    let jump = self.assistant.settings_jump.take();
                                    for (k, name) in sections.iter().enumerate() {
                                        if k > 0 {
                                            ui.add_space(12.);
                                        }
                                        let heading = ui.label(
                                            egui::RichText::new(tr(if k == 1 {
                                                "Own instructions"
                                            } else {
                                                name
                                            }))
                                            .strong()
                                            .size(13.)
                                            .color(super::workspace::accent(ui.visuals())),
                                        );
                                        if jump == Some(k) {
                                            heading.scroll_to_me(Some(egui::Align::TOP));
                                        }
                                        match k {
                                            0 => self.assistant_connection(ui),
                                            1 => self.assistant_instructions(ui),
                                            2 => self.assistant_permissions(ui),
                                            _ => self.assistant_limits(ui),
                                        }
                                    }
                                });
                        },
                    );
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if card_button(ui, tr("Done"), true).clicked() {
                            self.assistant.show_connection = false;
                        }
                        if card_button(ui, tr("Defaults"), false)
                            .on_hover_text(tr(
                                "Permissions, review, pictures, spend cap and Automatic as they \
                                 come; the connection and your instructions stay",
                            ))
                            .clicked()
                        {
                            let ai = &mut self.prefs.ai;
                            let fresh = super::settings::AiPrefs::default();
                            ai.permissions = fresh.permissions;
                            ai.pause_every = fresh.pause_every;
                            ai.picture_after_simulating = fresh.picture_after_simulating;
                            ai.spend_cap_usd = fresh.spend_cap_usd;
                            ai.model_auto = fresh.model_auto;
                        }
                    });
                });
            });
        self.assistant.show_connection &= open;
        if self.prefs.ai != before {
            self.prefs_dirty = true;
        }
    }

    /// Settings › Own instructions: at the start of every conversation, in every project.
    fn assistant_instructions(&mut self, ui: &mut egui::Ui) {
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        ui.label(
            egui::RichText::new(tr(
                "They go at the start of every conversation, in every project.",
            ))
            .size(12.)
            .weak(),
        );
        ui.add(
            egui::TextEdit::multiline(&mut self.prefs.ai.instructions)
                .hint_text(tr(
                    "For example: I work for a school uniform workshop. Measure in centimetres \
                     and use sizes by age. Ask me the size before exporting.",
                ))
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        );
        ui.label(
            egui::RichText::new(tr(
                "Each project also keeps its own notes, read at the start too.",
            ))
            .size(12.)
            .weak(),
        );
        self.assistant_notes_block(ui);
    }

    /// Settings › Permissions: what the Assistant may do without asking, by kind of step.
    fn assistant_permissions(&mut self, ui: &mut egui::Ui) {
        use super::settings::Permission;
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        ui.add(
            egui::Label::new(
                egui::RichText::new(tr(
                    "What it does inside the project is undone with Undo. What leaves the \
                     project is not.",
                ))
                .size(12.)
                .weak(),
            )
            .wrap(),
        );
        let p = &mut self.prefs.ai.permissions;
        let rows: [(&str, &str, &mut Permission); 5] = [
            (
                "Edit patterns and garments",
                "Drawing, sewing, changing fabrics and colours",
                &mut p.edit,
            ),
            (
                "Simulate and take pictures",
                "Moves the cloth; does not change the pattern",
                &mut p.simulate,
            ),
            (
                "Read what you attach",
                "Photos, tables, PDF, DXF and SVG",
                &mut p.read,
            ),
            (
                "Save the project",
                "Overwrites the project's file",
                &mut p.save,
            ),
            (
                "Export and write files",
                "OBJ, glTF, pictures, outside the project",
                &mut p.export,
            ),
        ];
        for (k, (name, hint, value)) in rows.into_iter().enumerate() {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 170.).max(120.));
                    ui.spacing_mut().item_spacing.y = 0.;
                    ui.label(egui::RichText::new(tr(name)).size(12.5));
                    ui.label(egui::RichText::new(tr(hint)).size(11.5).weak());
                });
                let label = |p: Permission| match p {
                    Permission::Free => tr("Without asking"),
                    Permission::Ask => tr("Ask first"),
                    Permission::Never => tr("Never"),
                };
                egui::ComboBox::from_id_salt(("assistant.permission", k))
                    .selected_text(label(*value))
                    .width(150.)
                    .show_ui(ui, |ui| {
                        for choice in [Permission::Free, Permission::Ask, Permission::Never] {
                            ui.selectable_value(value, choice, label(choice));
                        }
                    });
            });
        }
    }

    /// Settings › Limits and usage: the plan's limit or the context, the review pause,
    /// pictures, and the spend cap for API keys.
    fn assistant_limits(&mut self, ui: &mut egui::Ui) {
        use fashioncraft::assistant::short_count;
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let u = &self.assistant.usage;
        let decimal = |text: String| {
            if lang == i18n::Language::Spanish {
                text.replace('.', ",")
            } else {
                text
            }
        };
        let (headline, share) = match (&u.limit, u.context) {
            (Some(limit), _) => (
                format!(
                    "{:.0} % {} ({})",
                    limit.used_percent,
                    tr("of your plan's limit"),
                    limit.what
                ),
                Some(limit.used_percent / 100.),
            ),
            (None, Some((used, window))) => (
                format!(
                    "{:.0} % {}",
                    used as f64 * 100. / window.max(1) as f64,
                    tr("of the model's context")
                ),
                Some(used as f64 / window.max(1) as f64),
            ),
            _ => (tr("Nothing used yet in this conversation").to_owned(), None),
        };
        let mut detail = format!(
            "{}: {} {}",
            tr("This conversation"),
            decimal(short_count(u.input + u.output)),
            tr("tokens")
        );
        if u.priced {
            detail.push_str(&format!(" · ≈ ${:.2}", u.cost));
        }
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::hover());
            ring(ui, rect.center(), 11., 3., share.unwrap_or(0.) as f32);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.label(egui::RichText::new(headline).size(12.5));
                ui.label(egui::RichText::new(detail).size(11.5).weak());
            });
        });
        settings_row(ui, tr("Review"), |ui| {
            let mut on = self.prefs.ai.pause_every > 0;
            if ui
                .checkbox(&mut on, tr("Pause every"))
                .on_hover_text(tr(
                    "Stop after this many steps so you can look before it goes on (off: it works \
                     until the job is done)",
                ))
                .changed()
            {
                self.prefs.ai.pause_every = if on { 10 } else { 0 };
            }
            // Off keeps 0: the field then shows what turning it on gives.
            let mut every = if on { self.prefs.ai.pause_every } else { 10 };
            ui.add_enabled(on, egui::DragValue::new(&mut every).range(1..=500))
                .on_disabled_hover_text(tr("Turn on pausing first"));
            if on {
                self.prefs.ai.pause_every = every;
            }
            ui.label(tr("steps"));
        });
        settings_row(ui, tr("Pictures"), |ui| {
            let label = |after: bool| {
                if after {
                    tr("After each simulation")
                } else {
                    tr("Only when needed")
                }
            };
            egui::ComboBox::from_id_salt("assistant.pictures")
                .selected_text(label(self.prefs.ai.picture_after_simulating))
                .show_ui(ui, |ui| {
                    for after in [false, true] {
                        ui.selectable_value(
                            &mut self.prefs.ai.picture_after_simulating,
                            after,
                            label(after),
                        );
                    }
                });
        });
        let keyed = self.assistant_provider().needs_key();
        settings_row(ui, tr("Spend cap"), |ui| {
            ui.add_enabled(
                keyed,
                egui::DragValue::new(&mut self.prefs.ai.spend_cap_usd)
                    .range(0.0..=1000.0)
                    .speed(0.1)
                    .fixed_decimals(2)
                    .prefix("$ "),
            )
            .on_disabled_hover_text(tr("Only providers paid by API key have a spend cap"));
            ui.label(
                egui::RichText::new(tr("per conversation · API key only"))
                    .size(11.5)
                    .weak(),
            )
            .on_hover_text(tr(
                "It stops a conversation once it has cost this much, from published prices; 0: no cap",
            ));
        });
    }

    /// The conversation as text, for the clipboard: who said what, and each step with its
    /// result.
    fn assistant_transcript(&self) -> String {
        let mut out = String::new();
        for entry in &self.assistant.entries {
            match entry {
                Entry::You(t) => out.push_str(&format!("You: {t}\n\n")),
                Entry::Attached(names) => {
                    out.push_str(&format!("Attached: {}\n\n", names.join(", ")))
                }
                Entry::About(names) => out.push_str(&format!("About: {}\n\n", names.join(", "))),
                Entry::Model(t) => out.push_str(&format!("Assistant: {t}\n\n")),
                Entry::Tool {
                    name,
                    detail,
                    outcome,
                    ..
                } => {
                    out.push_str(&format!("· {name} {detail}\n"));
                    if let Some((error, text)) = outcome {
                        out.push_str(&format!(
                            "  {}{}\n",
                            if *error { "Error: " } else { "→ " },
                            text.replace('\n', "\n  ")
                        ));
                    }
                }
                Entry::Notice(t) | Entry::Problem(t) => out.push_str(&format!("({t})\n\n")),
                Entry::Paused(steps) => out.push_str(&format!("(Paused after {steps} steps)\n\n")),
                Entry::LongJob { steps, minutes, .. } => out.push_str(&format!(
                    "(A long job: {steps} steps, {minutes:.0} min)\n\n"
                )),
                Entry::Asked {
                    kind,
                    detail,
                    answer,
                } => out.push_str(&format!(
                    "(Asked first: {} {detail}: {})\n\n",
                    kind.asking(),
                    match answer {
                        None => "waiting",
                        Some(Answer::Allowed) => "allowed",
                        Some(Answer::Always) => "allowed in this project",
                        Some(Answer::Refused) => "not allowed",
                    }
                )),
            }
        }
        out
    }

    /// Adds one line to this conversation's log, `assistant-logs/<when it began>.jsonl` in the
    /// session folder: messages, tool calls and their results, without picture bytes, so a
    /// run can be looked at afterwards.
    fn assistant_log(&mut self, mut line: serde_json::Value) {
        let path = self.assistant.log.get_or_insert_with(|| {
            let when = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            self.output
                .join("assistant-logs")
                .join(format!("conversation-{when}.jsonl"))
        });
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.);
        line["at"] = json!((at * 10.).round() / 10.);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&*path)
        {
            use std::io::Write;
            let _ = writeln!(file, "{line}");
        }
    }

    fn assistant_log_update(&mut self, update: &Update) {
        let line = match update {
            Update::Event(Event::Text(t)) => json!({"assistant": t}),
            Update::Event(Event::Notice(t)) => json!({"notice": t}),
            Update::Event(Event::Retrying { attempt, of, error }) => {
                json!({"retrying": attempt, "of": of, "error": error})
            }
            Update::Event(Event::LongJob {
                steps,
                minutes,
                unsimulated,
            }) => json!({"long_job": steps, "minutes": minutes, "unsimulated": unsimulated}),
            Update::Event(Event::Paused { steps }) => json!({"paused_after_steps": steps}),
            // Who answered each request and with which model (null: a CLI's own default,
            // which it did not name).
            Update::Event(Event::Answered {
                seconds,
                provider,
                model,
            }) => json!({
                "model_seconds": (seconds * 10.).round() / 10.,
                "provider": provider.id(),
                "model": model,
            }),
            Update::Event(Event::Log(log)) => json!({"cli_log": log}),
            Update::Event(Event::Usage(u)) => json!({"usage": {
                "input": u.input, "cached": u.cached, "output": u.output, "cost_usd": u.cost_usd,
            }}),
            Update::Event(Event::ToolStarted { name, arguments }) => {
                json!({"tool": name, "arguments": arguments})
            }
            Update::Event(Event::ToolFinished {
                name,
                text,
                images,
                is_error,
            }) => {
                json!({"result": name, "error": is_error, "text": text, "pictures": images.len()})
            }
            Update::Permission { tool, .. } => json!({"asks_first": tool}),
            Update::Done(Err(e)) => json!({"failed": e}),
            Update::Done(Ok(())) => json!({"turn": "ended"}),
        };
        self.assistant_log(line);
    }

    /// The header under the window's title: Vicu with its state ring (see `vicu.rs`), who
    /// answers, the model (a menu while idle), then the usage ring with this
    /// conversation's tokens, and copy, settings and new chat while idle.
    fn assistant_header(&mut self, ui: &mut egui::Ui, settings: &Settings, busy: bool) {
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let state = self.assistant_state();
        let visuals = ui.visuals().clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            vicu::show(ui, 22., state).on_hover_text("Vicu");
            ui.label(
                egui::RichText::new(settings.provider.short_label())
                    .strong()
                    .size(12.5),
            )
            .on_hover_text(settings.provider.label());
            let auto = self.prefs.ai.model_auto && !settings.provider.suggested_models().is_empty();
            let model = match settings.model().trim() {
                _ if auto => match self.assistant.last_model.as_str() {
                    "" => tr("Automatic").to_owned(),
                    last => format!(
                        "{} · {}",
                        tr("Auto"),
                        fashioncraft::assistant::model_name(last)
                    ),
                },
                "" => tr("Default").to_owned(),
                id => fashioncraft::assistant::model_name(id),
            };
            if state == AssistantState::Waiting {
                ui.label(
                    egui::RichText::new(tr("waiting for your answer"))
                        .size(12.)
                        .color(visuals.warn_fg_color),
                );
            } else if busy {
                egui::Frame::new()
                    .fill(visuals.widgets.inactive.bg_fill)
                    .corner_radius(3.)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(&model).size(12.).weak());
                    });
            } else {
                self.assistant_model_menu(ui, settings, &model);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if !busy {
                    if super::icons::icon_only(
                        ui,
                        super::icons::Icon::PagePlus,
                        28.,
                        false,
                        tr("New chat"),
                    )
                    .clicked()
                    {
                        self.assistant_new_conversation();
                    }
                    if super::icons::icon_only(
                        ui,
                        super::icons::Icon::Sliders,
                        28.,
                        self.assistant.show_connection,
                        tr("Assistant settings"),
                    )
                    .clicked()
                    {
                        self.assistant.show_connection = !self.assistant.show_connection;
                    }
                    if !self.assistant.entries.is_empty()
                        && super::icons::icon_only(
                            ui,
                            super::icons::Icon::Duplicate,
                            28.,
                            false,
                            tr("Copy the conversation"),
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(self.assistant_transcript());
                        self.status = tr("Conversation copied").into();
                    }
                }
                self.assistant_usage_ring(ui);
            });
        });
    }

    /// The model menu: the provider's default, the models it suggests, the one set by hand,
    /// and Other… for the connection settings.
    fn assistant_model_menu(&mut self, ui: &mut egui::Ui, settings: &Settings, shown: &str) {
        let lang = self.prefs.language;
        let current = self.prefs.ai.model.trim().to_owned();
        let mut options: Vec<String> = vec![String::new()];
        options.extend(
            settings
                .provider
                .suggested_models()
                .iter()
                .map(|m| (*m).to_owned()),
        );
        if !options.contains(&current) {
            options.push(current.clone());
        }
        let mut chosen = None;
        let mut other = false;
        let suggested = !settings.provider.suggested_models().is_empty();
        let auto = self.prefs.ai.model_auto && suggested;
        let mut pick_auto = false;
        egui::ComboBox::from_id_salt("assistant.model")
            .selected_text(egui::RichText::new(shown).size(12.))
            .width(0.)
            .show_ui(ui, |ui| {
                if suggested
                    && ui
                        .selectable_label(auto, i18n::tr(lang, "Automatic"))
                        .on_hover_text(i18n::tr(
                            lang,
                            "A small model for simple steps, a large one for new garments and fixes",
                        ))
                        .clicked()
                {
                    pick_auto = true;
                }
                for id in &options {
                    let name = if id.is_empty() {
                        i18n::tr(lang, "Default").to_owned()
                    } else {
                        fashioncraft::assistant::model_name(id)
                    };
                    if ui.selectable_label(!auto && *id == current, name).clicked() {
                        chosen = Some(id.clone());
                    }
                }
                ui.separator();
                if ui
                    .selectable_label(false, i18n::tr(lang, "Other…"))
                    .clicked()
                {
                    other = true;
                }
            })
            .response
            .on_hover_text(i18n::tr(lang, "Model"));
        if pick_auto {
            self.prefs.ai.model_auto = true;
            self.prefs_dirty = true;
        }
        if let Some(id) = chosen.filter(|id| *id != current || auto) {
            self.prefs.ai.model = id;
            self.prefs.ai.model_auto = false;
            self.prefs_dirty = true;
        }
        if other {
            self.assistant.show_connection = true;
        }
    }

    /// A ring for the plan's limit (or, where the provider does not report one, how full the
    /// context is) and this conversation's tokens in thousands; details on hover.
    fn assistant_usage_ring(&self, ui: &mut egui::Ui) {
        use fashioncraft::assistant::short_count;
        let lang = self.prefs.language;
        let u = &self.assistant.usage;
        let total = u.input + u.output;
        let share = match (&u.limit, u.context) {
            (Some(limit), _) => Some(limit.used_percent / 100.),
            (None, Some((used, window))) => Some(used as f64 / window.max(1) as f64),
            _ => None,
        };
        if total == 0 && share.is_none() {
            return;
        }
        let decimal = |text: String| {
            if lang == i18n::Language::Spanish {
                text.replace('.', ",")
            } else {
                text
            }
        };
        let text = if total > 0 {
            decimal(short_count(total))
        } else {
            format!("{:.0} %", share.unwrap_or(0.) * 100.)
        };
        let mut hover = format!(
            "{} {} · {} {} · {} {}",
            short_count(u.input - u.cached.min(u.input)),
            i18n::tr(lang, "in"),
            short_count(u.output),
            i18n::tr(lang, "out"),
            short_count(u.cached),
            i18n::tr(lang, "cached")
        );
        if u.priced {
            hover.push_str(&format!(" · ≈ ${:.2}", u.cost));
        }
        match (&u.limit, u.context) {
            (Some(limit), _) => hover.push_str(&format!(
                "\n{:.0} % {} ({})",
                limit.used_percent,
                i18n::tr(lang, "of the usage limit used, as the provider reports it"),
                limit.what
            )),
            (None, Some((used, window))) => hover.push_str(&format!(
                "\n{} {} / {}",
                i18n::tr(lang, "Context:"),
                short_count(used),
                short_count(window)
            )),
            _ => {}
        }
        ui.label(
            egui::RichText::new(text)
                .size(12.)
                .color(ui.visuals().weak_text_color()),
        )
        .on_hover_text(&hover);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(16., 16.), egui::Sense::hover());
        let painter = ui.painter();
        let (c, r) = (rect.center(), 6.);
        painter.circle_stroke(
            c,
            r,
            egui::Stroke::new(2.2, ui.visuals().widgets.inactive.bg_fill),
        );
        let share = share.unwrap_or(0.).clamp(0., 1.) as f32;
        if share > 0. {
            let colour = if share > 0.85 {
                ui.visuals().warn_fg_color
            } else {
                super::workspace::accent(ui.visuals())
            };
            let points: Vec<egui::Pos2> = (0..=32)
                .map(|k| {
                    let a = -std::f32::consts::FRAC_PI_2
                        + std::f32::consts::TAU * share * k as f32 / 32.;
                    c + r * egui::vec2(a.cos(), a.sin())
                })
                .collect();
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.2, colour)));
        }
        response.on_hover_text(hover);
    }

    /// What the Assistant is doing now: thinking while the model answers, working while a
    /// step runs in the project.
    pub(super) fn assistant_state(&self) -> AssistantState {
        AssistantState::from_activity(
            self.assistant_waiting(),
            self.assistant_busy(),
            matches!(
                self.assistant.entries.last(),
                Some(Entry::Tool { outcome: None, .. })
            ),
        )
    }

    /// The Assistant waits for the person: paused for a review, or a step asks first.
    fn assistant_waiting(&self) -> bool {
        self.assistant.asking.is_some()
            || (!self.assistant_busy()
                && matches!(self.assistant.entries.last(), Some(Entry::Paused(_))))
    }

    /// This project, for "Always in this project": its file, or "" before it is saved.
    fn assistant_project_key(&self) -> String {
        self.document
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    }

    /// Answers the step whose card waits, and marks the card.
    fn assistant_answer_asked(&mut self, answer: Answer) {
        let Some(reply) = self.assistant.asking.take() else {
            return;
        };
        let _ = reply.send(answer != Answer::Refused);
        if let Some(asked) = self.assistant.asked_at.take()
            && let Some(Entry::Tool { started, .. }) = self
                .assistant
                .entries
                .iter_mut()
                .rev()
                .find(|e| matches!(e, Entry::Tool { outcome: None, .. }))
        {
            *started += asked.elapsed();
        }
        let mut asked_kind = None;
        if let Some(Entry::Asked {
            kind, answer: said, ..
        }) = self
            .assistant
            .entries
            .iter_mut()
            .rev()
            .find(|e| matches!(e, Entry::Asked { answer: None, .. }))
        {
            *said = Some(answer);
            asked_kind = Some(*kind);
        }
        if answer == Answer::Always
            && let Some(kind) = asked_kind
        {
            let key = self.assistant_project_key();
            self.assistant.always.insert((key, kind));
        }
    }

    /// The main toolbar's Assistant button; a click opens or closes the window.
    pub(super) fn assistant_toolbar_button(
        &self,
        ui: &mut egui::Ui,
        compact: bool,
    ) -> egui::Response {
        let lang = self.prefs.language;
        let open = self.assistant.open;
        let state = self.assistant_state();
        let tip = match (open, state) {
            (true, _) => "Close the Assistant",
            (false, AssistantState::Thinking) => "Open the Assistant; it is thinking",
            (false, AssistantState::Working) => "Open the Assistant; it is working",
            (false, AssistantState::Waiting) => "Open the Assistant; it is waiting for your answer",
            (false, AssistantState::Idle) => "Open the Assistant",
        };
        toolbar_button(
            ui,
            i18n::tr(lang, "Assistant"),
            open,
            state,
            compact,
            i18n::tr(lang, tip),
        )
    }

    /// Whether the Assistant has what it needs to answer (a model, a key when one is needed).
    pub(super) fn assistant_ready(&mut self) -> bool {
        self.assistant_settings().missing().is_none()
    }

    pub(super) fn assistant_busy(&self) -> bool {
        self.assistant.worker.is_some()
    }

    /// How many entries the chat shows (for the demo mode).
    pub(super) fn assistant_entries(&self) -> usize {
        self.assistant.entries.len()
    }

    pub(super) fn assistant_window(&mut self, ctx: &egui::Context) {
        // Development builds can send a first message on their own, for end-to-end tests
        // against a stand-in server.
        if cfg!(debug_assertions) && !self.assistant.test_message_checked {
            self.assistant.test_message_checked = true;
            // Files to attach, as the paperclip and a drop attach them; sent with
            // FASHIONCRAFT_ASSISTANT_SEND when it is given too.
            if let Ok(files) = std::env::var("FASHIONCRAFT_ASSISTANT_ATTACH") {
                self.assistant.open = true;
                let paths = files
                    .split(';')
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from);
                self.assistant_attach_paths(paths.collect());
            }
            if let Ok(text) = std::env::var("FASHIONCRAFT_ASSISTANT_SEND") {
                self.assistant.open = true;
                // A test message never reaches a provider on the internet: with a mistyped or
                // unread preferences file the address would be the real API's.
                let address = self.assistant_settings().base_url().to_owned();
                if fashioncraft::assistant::is_local_address(&address) {
                    self.assistant.input = text;
                    self.assistant_send(ctx);
                } else {
                    self.assistant.entries.push(Entry::Problem(format!(
                        "FASHIONCRAFT_ASSISTANT_SEND talks only to a server on this computer, \
                         such as scripts/assistant-stand-in.py, and the address is {address}. \
                         Nothing was sent."
                    )));
                }
            }
        }
        self.assistant_updates(ctx);
        // Read every frame, so a ⌘V made elsewhere is not taken for one in the chat later.
        let paste_key = super::native_menu::take_paste_key();
        // A screenshot of the 3D view shows the garment, not this chat over it.
        let shooting = self.assistant_shooting();
        if !shooting {
            self.assistant_settings_window(ctx);
        }
        if !self.assistant.open || shooting {
            return;
        }
        let input_id = egui::Id::new("assistant.input");
        self.assistant_take_files(ctx, input_id, paste_key);
        // The chat itself is the dock's Assistant panel (`assistant_panel`): pinned in the
        // drawer, floating, or a flyout from the rail.
    }

    /// Whether an agent is taking a screenshot of the 3D view, which shows the garment and
    /// not the chat over it.
    fn assistant_shooting(&self) -> bool {
        matches!(
            self.agent.running,
            Some((
                _,
                super::agent_hub::Pending::Screenshot {
                    whole_window: false,
                    ..
                }
            ))
        )
    }

    /// The Assistant's chat: header, conversation, message box and send button.
    pub(super) fn assistant_panel(&mut self, ui: &mut egui::Ui) {
        if self.assistant_shooting() {
            return;
        }
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let busy = self.assistant.worker.is_some();
        let asking = self.assistant.asking.is_some();
        let waiting = self.assistant_waiting();
        let input_id = egui::Id::new("assistant.input");
        let dragging_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        {
            let ui: &mut egui::Ui = ui;
            {
                // Every text in the chat can be selected and copied.
                ui.style_mut().interaction.selectable_labels = true;
                let settings = self.assistant_settings();
                let accent = super::workspace::accent(ui.visuals());
                self.assistant_header(ui, &settings, busy);
                if let Some(missing) = settings.missing() {
                    // What is missing, and the way to the settings that fix it.
                    ui.add_space(2.);
                    egui::Frame::new()
                        .fill(ui.visuals().warn_fg_color.gamma_multiply(0.12))
                        .corner_radius(6.)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&missing)
                                        .size(12.)
                                        .color(ui.visuals().warn_fg_color),
                                )
                                .wrap(),
                            );
                            if ui.link(tr("Open the Assistant's settings")).clicked() {
                                self.assistant.show_connection = true;
                                self.assistant.settings_section = 0;
                                self.assistant.settings_jump = Some(0);
                            }
                        });
                }
                ui.add_space(4.);
                // The message box's height as last drawn (with its attachments), so the
                // conversation above takes exactly the rest and the window never grows.
                let input_height_id = egui::Id::new("assistant.input_height");
                let mut resume = false;
                let mut restore = None;
                let mut suggestion = None;
                let input_height = ui
                    .ctx()
                    .data(|d| d.get_temp::<f32>(input_height_id))
                    .unwrap_or(112.);
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - input_height).max(80.))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.;
                        if self.assistant.entries.is_empty() {
                            suggestion = self.assistant_new_chat(ui);
                        }
                        restore = self.assistant_turns(ui, busy);
                        // The step in progress shows in the answer's steps; this line says when
                        // the model thinks between steps, or that it stops.
                        let running = matches!(
                            self.assistant.entries.last(),
                            Some(Entry::Tool { outcome: None, .. })
                        );
                        let stopping = self
                            .assistant
                            .worker
                            .as_ref()
                            .is_some_and(|w| w.stop.load(Ordering::Relaxed));
                        if busy && !asking && (stopping || !running) {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(12.).color(accent));
                                ui.weak(if stopping {
                                    tr("Stopping after this step…")
                                } else {
                                    tr("Thinking…")
                                });
                            });
                        }
                    });
                if let Some(at) = restore {
                    self.assistant_restore(at);
                }
                let choice = ctx.data_mut(|d| {
                    let choice = d.get_temp::<Choice>(egui::Id::new(CHOICE));
                    d.remove::<Choice>(egui::Id::new(CHOICE));
                    choice
                });
                match choice {
                    Some(Choice::Permission(answer)) => self.assistant_answer_asked(answer),
                    Some(Choice::Continue) => resume = true,
                    Some(Choice::Simpler(simpler)) => {
                        for e in &mut self.assistant.entries {
                            if let Entry::LongJob { answered, .. } = e {
                                *answered = true;
                            }
                        }
                        if simpler {
                            // It stops after this step and the request goes then.
                            if let Some(worker) = &self.assistant.worker {
                                worker.stop.store(true, Ordering::Relaxed);
                            }
                            self.assistant.queued = Some(
                                tr("Do it the simpler way: start from the drafted garment, \
                                    simulate it and show it to me; we add the details after.")
                                .to_owned(),
                            );
                        }
                    }
                    Some(Choice::BackBeforePause) => {
                        if let Some(&at) = self.assistant.restore_points.keys().next_back() {
                            self.assistant_restore(at);
                        }
                    }
                    None => {}
                }
                if resume {
                    self.assistant.input = tr("Continue.").to_owned();
                    self.assistant_send(ctx);
                }
                if let Some(Suggestion { text, photo }) = suggestion {
                    self.assistant.input = text;
                    if photo {
                        // A photo first: it goes when the person sends.
                        let dialog = rfd::AsyncFileDialog::new()
                            .set_title(tr("Attach files"))
                            .add_filter(tr("Pictures"), &["png", "jpg", "jpeg", "bmp", "tga"]);
                        self.spawn_pick_files(dialog, move |atelier, ctx, paths| {
                            if let Some(paths) = paths {
                                atelier.assistant_attach_paths(paths);
                            }
                            ctx.memory_mut(|m| m.request_focus(input_id));
                        });
                    } else {
                        self.assistant_send(ctx);
                    }
                }
                let below_top = ui.cursor().top();
                ui.add_space(6.);
                // The message field and its send button share one rounded box, as chat apps
                // draw it. Enter sends; Shift+Enter starts a new line.
                let focused = ui.memory(|m| m.has_focus(input_id));
                let enter = focused
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                let stroke = if focused {
                    egui::Stroke::new(1., accent.gamma_multiply(0.8))
                } else {
                    ui.visuals().widgets.inactive.bg_stroke
                };
                let input_box = egui::Frame::new()
                    .fill(ui.visuals().extreme_bg_color)
                    .stroke(stroke)
                    .corner_radius(6.)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        if dragging_files {
                            ui.label(
                                egui::RichText::new(tr("Drop the files here to attach them"))
                                    .color(accent),
                            );
                        }
                        // Not while it works: the selection is then the assistant's.
                        let pieces = if busy {
                            Vec::new()
                        } else {
                            self.assistant_chip_pieces()
                        };
                        if !pieces.is_empty() {
                            let names: Vec<String> =
                                pieces.iter().map(|(_, name)| name.clone()).collect();
                            if piece_chip(ui, lang, &piece_chip_label(lang, &names))
                                .is_some_and(|x| x.clicked())
                            {
                                self.assistant.piece_dismissed =
                                    pieces.into_iter().map(|(id, _)| id).collect();
                            }
                        }
                        if !self.assistant.pending.is_empty() {
                            self.assistant_chips(ui);
                        }
                        if let Some(note) = &self.assistant.attach_note {
                            ui.add(
                                egui::Label::new(egui::RichText::new(note).small().weak())
                                    .truncate(),
                            );
                        }
                        if let Some(next) = &self.assistant.queued
                            && queued_row(ui, lang, next)
                        {
                            // × takes it back into the box, to change or delete.
                            let next = self.assistant.queued.take().unwrap_or_default();
                            self.assistant.input = if self.assistant.input.trim().is_empty() {
                                next
                            } else {
                                format!("{next}\n{}", self.assistant.input)
                            };
                        }
                        // A long message scrolls inside the box instead of growing it.
                        let field = egui::ScrollArea::vertical()
                            .id_salt("assistant.input_scroll")
                            .max_height(INPUT_MAX_HEIGHT)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.assistant.input)
                                        .id(input_id)
                                        .frame(egui::Frame::NONE)
                                        .hint_text(tr(if waiting {
                                            "Or tell it something else (Enter sends)"
                                        } else if busy {
                                            "Write the next instruction; it goes when this ends"
                                        } else if cfg!(target_os = "macos") {
                                            "Write, or paste a picture with ⌘V (Enter sends)"
                                        } else {
                                            "Write, or paste a picture with Ctrl+V (Enter sends)"
                                        }))
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY),
                                )
                            })
                            .inner;
                        super::demo::mark(ui.ctx(), "assistant.input", field.rect);
                        ui.horizontal(|ui| {
                            let attach = ui
                                .add(|ui: &mut egui::Ui| {
                                    ghost_button(ui, super::icons::Icon::Paperclip, tr("Attach"))
                                })
                                .on_hover_text(tr(
                                    "Pictures, PDFs, text, CSV tables and DXF or SVG patterns. You can also drop files here or paste a picture with Cmd+V.",
                                ));
                            super::demo::mark(ui.ctx(), "assistant.attach", attach.rect);
                            if attach.clicked() {
                                let dialog = rfd::AsyncFileDialog::new()
                                    .set_title(tr("Attach files"))
                                    .add_filter(
                                        tr("Pictures, documents, tables and patterns"),
                                        &[
                                            "png", "jpg", "jpeg", "bmp", "tga", "pdf", "txt", "md",
                                            "csv", "tsv", "json", "dxf", "svg",
                                        ],
                                    )
                                    .add_filter(tr("All files"), &["*"]);
                                self.spawn_pick_files(dialog, |atelier, _ctx, paths| {
                                    if let Some(paths) = paths {
                                        atelier.assistant_attach_paths(paths);
                                    }
                                });
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if asking {
                                        // Something else instead: the step is refused, the
                                        // turn stops after it, and the message goes then.
                                        let next = self.assistant.input.trim().to_owned();
                                        let send = ui.add_enabled(
                                            !next.is_empty(),
                                            egui::Button::new(
                                                egui::RichText::new(tr("Send"))
                                                    .strong()
                                                    .color(super::workspace::on_accent(
                                                        ui.visuals(),
                                                    )),
                                            )
                                            .fill(accent)
                                            .stroke(egui::Stroke::NONE)
                                            .corner_radius(3.)
                                            .min_size(egui::vec2(0., 28.)),
                                        )
                                        .on_disabled_hover_text(tr("Write a message first"));
                                        if (send.clicked() || enter) && !next.is_empty() {
                                            if let Some(worker) = &self.assistant.worker {
                                                worker.stop.store(true, Ordering::Relaxed);
                                            }
                                            self.assistant_answer_asked(Answer::Refused);
                                            self.assistant.queued = Some(next);
                                            self.assistant.input.clear();
                                        }
                                    } else if busy {
                                        let stop = ui.add(|ui: &mut egui::Ui| {
                                            outline_button(ui, super::icons::Icon::Stop, tr("Stop"))
                                        });
                                        super::demo::mark(ui.ctx(), "assistant.stop", stop.rect);
                                        if stop.clicked()
                                            && let Some(worker) = &self.assistant.worker
                                        {
                                            worker.stop.store(true, Ordering::Relaxed);
                                        }
                                        // Enter keeps the message for when this turn ends.
                                        let next = self.assistant.input.trim().to_owned();
                                        if enter && !next.is_empty() {
                                            self.assistant.queued =
                                                Some(match self.assistant.queued.take() {
                                                    Some(before) => format!("{before}\n{next}"),
                                                    None => next,
                                                });
                                            self.assistant.input.clear();
                                        }
                                    } else {
                                        let ready = !self.assistant.input.trim().is_empty()
                                            || !self.assistant.pending.is_empty();
                                        let send = ui.add_enabled(
                                            ready,
                                            egui::Button::new(
                                                egui::RichText::new(tr("Send"))
                                                    .strong()
                                                    .color(super::workspace::on_accent(
                                                        ui.visuals(),
                                                    )),
                                            )
                                            .fill(accent)
                                            .stroke(egui::Stroke::NONE)
                                            .corner_radius(3.)
                                            .min_size(egui::vec2(0., 28.)),
                                        )
                                        .on_disabled_hover_text(tr(
                                            "Write a message or attach a file first",
                                        ));
                                        super::demo::mark(ui.ctx(), "assistant.send", send.rect);
                                        if (send.clicked() || enter) && ready {
                                            self.assistant_send(ctx);
                                            ctx.memory_mut(|m| m.request_focus(input_id));
                                        }
                                    }
                                },
                            );
                        });
                    });
                ui.label(
                    egui::RichText::new(tr(match (busy, cfg!(target_os = "macos")) {
                        _ if asking => {
                            "What it may do without asking is chosen in Settings › Permissions."
                        }
                        (true, true) => {
                            "Stop ends after the step in progress; what is done is undone with ⌘Z."
                        }
                        (true, false) => {
                            "Stop ends after the step in progress; what is done is undone with Ctrl+Z."
                        }
                        (false, true) => "Every change is undone with Undo (⌘Z).",
                        (false, false) => "Every change is undone with Undo (Ctrl+Z).",
                    }))
                    .small()
                    .weak(),
                );
                let _ = input_box;
                let used = ui.cursor().top() - below_top;
                if (used - input_height).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(input_height_id, used));
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    /// The chat turn by turn: the person's messages as they are; each answer under the
    /// assistant's name once, with what it said before acting, its plan, its steps folded into
    /// one line, the check after simulating, and what it said at the end.
    /// Returns the place of a message whose "Back to before this message" was clicked.
    fn assistant_turns(&self, ui: &mut egui::Ui, busy: bool) -> Option<usize> {
        let entries = &self.assistant.entries;
        let answers = |e: &Entry| matches!(e, Entry::Model(_) | Entry::Tool { .. });
        let mut restore = None;
        let mut i = 0;
        while i < entries.len() {
            if !answers(&entries[i]) {
                self.assistant_entry(ui, &entries[i]);
                if !busy
                    && matches!(entries[i], Entry::You(_))
                    && self.assistant.restore_points.contains_key(&i)
                    && self.assistant_restore_button(ui)
                {
                    restore = Some(i);
                }
                i += 1;
                continue;
            }
            let end = (i..entries.len())
                .find(|&k| {
                    matches!(
                        entries[k],
                        Entry::You(_) | Entry::Attached(_) | Entry::About(_)
                    )
                })
                .unwrap_or(entries.len());
            let last = end == entries.len();
            self.assistant_answer(ui, i, &entries[i..end], busy && last, last);
            i = end;
        }
        restore
    }

    /// "Back to before this message", under a message of the person's, at the right.
    fn assistant_restore_button(&self, ui: &mut egui::Ui) -> bool {
        let lang = self.prefs.language;
        let mut clicked = false;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let label = i18n::tr(lang, "Back to before this message");
            let weak = ui.visuals().weak_text_color();
            let galley = ui.painter().layout_no_wrap(
                label.to_owned(),
                egui::FontId::proportional(11.5),
                weak,
            );
            let size = egui::vec2(12. + 5. + galley.size().x + 8., 22.);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            let ink = if response.hovered() {
                ui.visuals().text_color()
            } else {
                weak
            };
            let icon = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 10., rect.center().y),
                egui::vec2(12., 12.),
            );
            super::icons::glyph(ui.painter(), icon, super::icons::Icon::Restore, ink, 1.3);
            ui.painter().galley_with_override_text_color(
                egui::pos2(icon.right() + 5., rect.center().y - galley.size().y / 2.),
                galley,
                ink,
            );
            clicked = response
                .on_hover_text(i18n::tr(
                    lang,
                    "Put the project back as it was before this message (Undo brings it back)",
                ))
                .clicked();
        });
        clicked
    }

    /// One answer under Vicu's name: `key` tells its folded steps apart; `running` while its
    /// turn goes on; `latest` for the conversation's last answer, the only one whose Vicu shows
    /// what the Assistant is doing.
    fn assistant_answer(
        &self,
        ui: &mut egui::Ui,
        key: usize,
        answer: &[Entry],
        running: bool,
        latest: bool,
    ) {
        let lang = self.prefs.language;
        let accent = super::workspace::accent(ui.visuals());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            vicu::show(ui, 16., vicu::turn_state(latest, self.assistant_state()));
            ui.label(egui::RichText::new("Vicu").size(11.).strong().color(accent))
                .on_hover_text(i18n::tr(lang, "Assistant"));
        });
        let tools: Vec<usize> = answer
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, Entry::Tool { .. }))
            .map(|(k, _)| k)
            .collect();
        let (Some(&first), Some(&last)) = (tools.first(), tools.last()) else {
            for entry in answer {
                self.assistant_said(ui, entry);
            }
            return;
        };
        for entry in &answer[..first] {
            self.assistant_said(ui, entry);
        }
        let plan = answer.iter().rev().find_map(|e| match e {
            Entry::Tool {
                name, arguments, ..
            } if name == "plan" => Some(arguments),
            _ => None,
        });
        if let Some(plan) = plan {
            plan_card(ui, lang, plan, running);
        }
        self.assistant_steps(ui, key, &answer[first..=last], running);
        // A long job's open card stays in sight, out of the folded steps.
        for entry in &answer[first..=last] {
            if matches!(
                entry,
                Entry::LongJob {
                    answered: false,
                    ..
                }
            ) {
                self.assistant_entry(ui, entry);
            }
        }
        check_card(ui, lang, answer);
        for entry in &answer[last + 1..] {
            self.assistant_said(ui, entry);
        }
    }

    /// What the assistant wrote, without its name (the answer shows it once), or a notice.
    fn assistant_said(&self, ui: &mut egui::Ui, entry: &Entry) {
        match entry {
            Entry::Model(text) => {
                ui.add(egui::Label::new(text).wrap().selectable(true));
            }
            other => self.assistant_entry(ui, other),
        }
    }

    /// An answer's steps in the project, folded into "7 steps in the project · 14 s"; a click
    /// opens them: each with its mark, name and detail, a failure's message, what the model
    /// said between them, and their pictures. Open while the turn runs.
    fn assistant_steps(&self, ui: &mut egui::Ui, key: usize, span: &[Entry], running: bool) {
        let lang = self.prefs.language;
        let visuals = ui.visuals().clone();
        let steps: Vec<&Entry> = span
            .iter()
            .filter(|e| matches!(e, Entry::Tool { name, .. } if name != "plan"))
            .collect();
        if steps.is_empty() {
            return;
        }
        // The whole turn, the model's thinking included: the steps alone take moments.
        let seconds: f32 = match self.assistant.turn_times.range(..key).next_back() {
            Some((_, (start, end))) => end
                .unwrap_or_else(std::time::Instant::now)
                .duration_since(*start)
                .as_secs_f32(),
            None => steps
                .iter()
                .map(|e| match e {
                    Entry::Tool {
                        seconds, started, ..
                    } => seconds.unwrap_or_else(|| started.elapsed().as_secs_f32()),
                    _ => 0.,
                })
                .sum(),
        };
        let id = egui::Id::new(("assistant.steps", key));
        let open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(running);
        let green = Color32::from_rgb(0x7c, 0xc4, 0x7f);
        egui::Frame::new()
            .fill(visuals.extreme_bg_color)
            .stroke(visuals.widgets.noninteractive.bg_stroke)
            .corner_radius(6.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (rect, header) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 30.),
                    egui::Sense::click(),
                );
                let painter = ui.painter();
                let c = egui::pos2(rect.left() + 16., rect.center().y);
                let chevron = if open {
                    vec![
                        c + egui::vec2(-4., -2.),
                        c + egui::vec2(0., 2.),
                        c + egui::vec2(4., -2.),
                    ]
                } else {
                    vec![
                        c + egui::vec2(-2., -4.),
                        c + egui::vec2(2., 0.),
                        c + egui::vec2(-2., 4.),
                    ]
                };
                painter.add(egui::Shape::line(
                    chevron,
                    egui::Stroke::new(1.6, visuals.weak_text_color()),
                ));
                let label = format!(
                    "{} {}",
                    steps.len(),
                    i18n::tr(
                        lang,
                        if steps.len() == 1 {
                            "step in the project"
                        } else {
                            "steps in the project"
                        }
                    )
                );
                painter.text(
                    egui::pos2(rect.left() + 28., rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.),
                    visuals.text_color(),
                );
                painter.text(
                    egui::pos2(rect.right() - 10., rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    duration_text(seconds),
                    egui::FontId::proportional(12.),
                    visuals.weak_text_color(),
                );
                if header.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(id, !open));
                }
                if !open {
                    return;
                }
                ui.add(egui::Separator::default().spacing(0.));
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.;
                        for entry in span {
                            match entry {
                                Entry::Tool { name, .. } if name == "plan" => {}
                                Entry::Tool {
                                    name,
                                    detail,
                                    outcome,
                                    pictures,
                                    started,
                                    ..
                                } => {
                                    let progress = outcome
                                        .is_none()
                                        .then(|| self.assistant_progress(name, *started));
                                    ui.horizontal(|ui| {
                                        if let Some((text, _)) = &progress {
                                            // The step in progress: its time at the right.
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        egui::RichText::new(text)
                                                            .size(11.)
                                                            .monospace()
                                                            .weak(),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.add(
                                                                egui::Spinner::new()
                                                                    .size(11.)
                                                                    .color(
                                                                        super::workspace::accent(
                                                                            &visuals,
                                                                        ),
                                                                    ),
                                                            );
                                                            ui.label(
                                                                egui::RichText::new(i18n::tr(
                                                                    lang,
                                                                    tool_label(name),
                                                                ))
                                                                .size(12.)
                                                                .strong(),
                                                            );
                                                        },
                                                    );
                                                },
                                            );
                                            return;
                                        }
                                        match outcome {
                                            None => {
                                                ui.add(
                                                    egui::Spinner::new()
                                                        .size(11.)
                                                        .color(super::workspace::accent(&visuals)),
                                                );
                                            }
                                            Some((false, _)) => {
                                                ui.label(
                                                    egui::RichText::new("✓").color(green).strong(),
                                                );
                                            }
                                            Some((true, _)) => {
                                                ui.label(
                                                    egui::RichText::new("✗")
                                                        .color(visuals.error_fg_color)
                                                        .strong(),
                                                );
                                            }
                                        }
                                        ui.label(
                                            egui::RichText::new(i18n::tr(lang, tool_label(name)))
                                                .size(12.),
                                        );
                                        if !detail.is_empty() {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(detail)
                                                        .size(11.)
                                                        .monospace()
                                                        .weak(),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    });
                                    if let Some((_, Some(share))) = progress {
                                        let (bar, _) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 4.),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            bar,
                                            2.,
                                            Color32::from_white_alpha(26),
                                        );
                                        let mut filled = bar;
                                        filled.set_width(bar.width() * share.clamp(0., 1.));
                                        ui.painter().rect_filled(
                                            filled,
                                            2.,
                                            super::workspace::accent(&visuals),
                                        );
                                        ui.ctx().request_repaint_after(
                                            std::time::Duration::from_millis(100),
                                        );
                                    }
                                    if let Some((true, text)) = outcome {
                                        let shown: String = text.chars().take(400).collect();
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(shown)
                                                    .size(11.)
                                                    .color(visuals.error_fg_color),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    if !pictures.is_empty() {
                                        ui.horizontal(|ui| {
                                            for texture in pictures {
                                                ui.add(
                                                    egui::Image::new(texture)
                                                        .max_height(64.)
                                                        .corner_radius(4.),
                                                );
                                            }
                                        });
                                    }
                                }
                                Entry::Model(text) => {
                                    ui.label(egui::RichText::new(text).size(11.5).italics().weak());
                                }
                                Entry::LongJob {
                                    answered: false, ..
                                } => {}
                                other => self.assistant_entry(ui, other),
                            }
                        }
                    });
            });
    }

    /// How far the step in progress is: "1,8 de 3,0 s" and the share done while it simulates
    /// for a set time, else its seconds so far.
    fn assistant_progress(&self, name: &str, started: std::time::Instant) -> (String, Option<f32>) {
        let lang = self.prefs.language;
        if self.assistant.asking.is_some() {
            return (i18n::tr(lang, "waiting for your answer").to_owned(), None);
        }
        let number = |n: f64| {
            let text = format!("{n:.1}");
            if lang == i18n::Language::Spanish {
                text.replace('.', ",")
            } else {
                text
            }
        };
        if name == "simulate"
            && let Some((_, super::agent_hub::Pending::Simulate { until, seconds, .. })) =
                &self.agent.running
        {
            let left = until
                .saturating_duration_since(std::time::Instant::now())
                .as_secs_f64();
            let done = (seconds - left).clamp(0., *seconds);
            return (
                format!(
                    "{} {} {} s",
                    number(done),
                    i18n::tr(lang, "of"),
                    number(*seconds)
                ),
                Some((done / seconds.max(0.01)) as f32),
            );
        }
        (format!("{:.0} s", started.elapsed().as_secs_f32()), None)
    }

    fn assistant_entry(&self, ui: &mut egui::Ui, entry: &Entry) {
        let lang = self.prefs.language;
        let tr = |text| i18n::tr(lang, text);
        let accent = super::workspace::accent(ui.visuals());
        match entry {
            // The person's messages sit in a bubble at the right.
            Entry::You(text) => {
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    let width = ui.available_width() * 0.82;
                    egui::Frame::new()
                        .fill(ui.visuals().widgets.inactive.bg_fill)
                        .corner_radius(egui::CornerRadius {
                            nw: 12,
                            ne: 12,
                            sw: 12,
                            se: 4,
                        })
                        .inner_margin(egui::Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.set_max_width(width);
                            ui.add(egui::Label::new(text).wrap().selectable(true));
                        });
                });
            }
            // The pieces the message is about, at the right above it, as the chip was.
            Entry::About(names) => {
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    piece_chip(ui, lang, &piece_chip_label(lang, names));
                });
            }
            // The files sent, at the right above the message: pictures as thumbnails.
            Entry::Attached(names) => {
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for name in names {
                            match self.assistant.thumbs.get(name) {
                                Some(texture) => {
                                    ui.add(
                                        egui::Image::new(texture)
                                            .max_height(72.)
                                            .max_width(120.)
                                            .corner_radius(6.),
                                    )
                                    .on_hover_text(name);
                                }
                                None => {
                                    ui.label(egui::RichText::new(format!("📄 {name}")).small());
                                }
                            }
                        }
                    });
                });
            }
            // The assistant's answers read as text, under its name in FashionCraft's colour.
            Entry::Model(text) => {
                ui.label(
                    egui::RichText::new(tr("Assistant"))
                        .small()
                        .strong()
                        .color(accent),
                );
                ui.add(egui::Label::new(text).wrap().selectable(true));
            }
            // Each step in the project: a quiet row with its mark, name and detail.
            Entry::Tool {
                name,
                detail,
                outcome,
                pictures,
                ..
            } => {
                let (mark, color) = match outcome {
                    None => ("…", ui.visuals().weak_text_color()),
                    Some((false, _)) => ("✓", Color32::from_rgb(0x57, 0xab, 0x5a)),
                    Some((true, _)) => ("✗", ui.visuals().error_fg_color),
                };
                let frame = egui::Frame::new()
                    .fill(ui.visuals().extreme_bg_color)
                    .corner_radius(6.)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(mark).color(color).strong());
                            ui.label(egui::RichText::new(tr(tool_label(name))).small());
                            if !detail.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(detail).small().monospace().weak(),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                        if let Some((true, text)) = outcome {
                            let shown: String = text.chars().take(1200).collect();
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(shown)
                                        .small()
                                        .color(ui.visuals().error_fg_color),
                                )
                                .wrap(),
                            );
                        }
                        for texture in pictures {
                            let size = texture.size_vec2();
                            let width = size.x.min(PICTURE_WIDTH).min(ui.available_width());
                            ui.add(
                                egui::Image::new(texture)
                                    .fit_to_exact_size(egui::vec2(
                                        width,
                                        width * size.y / size.x.max(1.),
                                    ))
                                    .corner_radius(6.),
                            );
                        }
                    });
                if let Some((_, text)) = outcome {
                    let shown: String = text.chars().take(1200).collect();
                    frame.response.on_hover_text(shown);
                }
            }
            Entry::Notice(text) => {
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(text).small().italics().weak());
                });
            }
            // A review pause: a card, with Continue and Back while it is the last thing said.
            Entry::Paused(steps) => {
                let waiting = !self.assistant_busy()
                    && self
                        .assistant
                        .entries
                        .last()
                        .is_some_and(|last| std::ptr::eq(last, entry));
                let visuals = ui.visuals().clone();
                egui::Frame::new()
                    .fill(visuals.extreme_bg_color)
                    .stroke(visuals.widgets.noninteractive.bg_stroke)
                    .corner_radius(6.)
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.;
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {steps} {}",
                                tr("Paused after"),
                                tr("steps")
                            ))
                            .strong(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr(
                                    "Look at how it goes in the 3D view. You can go on, tell it \
                                     something else or go back.",
                                ))
                                .size(12.)
                                .weak(),
                            )
                            .wrap(),
                        );
                        if waiting {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.;
                                if card_button(ui, tr("Continue"), true)
                                    .on_hover_text(tr(
                                        "Go on from where it paused, with everything so far",
                                    ))
                                    .clicked()
                                {
                                    choose(ui, Choice::Continue);
                                }
                                if card_button(ui, tr("Back to before the pause"), false)
                                    .on_hover_text(tr(
                                        "Put the project back as it was before these steps (Undo \
                                         brings them back)",
                                    ))
                                    .clicked()
                                {
                                    choose(ui, Choice::BackBeforePause);
                                }
                            });
                        }
                    });
            }
            // A long job: what it has taken, and a simpler way, while it goes on.
            Entry::LongJob {
                steps,
                minutes,
                unsimulated,
                answered,
            } => {
                let visuals = ui.visuals().clone();
                let mut text = format!(
                    "{} {steps} {}, {} {}.",
                    tr("This job is getting long:"),
                    tr("steps"),
                    duration_text(*minutes as f32 * 60.),
                    tr("of the model's time")
                );
                if *unsimulated >= *steps {
                    text.push_str(&format!(" {}", tr("Nothing is on the body yet.")));
                } else if *unsimulated > 0 {
                    text.push_str(&format!(
                        " {} {unsimulated} {}.",
                        tr("Not simulated for"),
                        tr("steps")
                    ));
                }
                if *answered {
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(text).small().italics().weak());
                    });
                    return;
                }
                egui::Frame::new()
                    .fill(visuals.extreme_bg_color)
                    .stroke(visuals.widgets.noninteractive.bg_stroke)
                    .corner_radius(6.)
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.;
                        ui.add(egui::Label::new(egui::RichText::new(&text).strong()).wrap());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr(
                                    "A simpler way is often quicker: start from the drafted \
                                     garment, simulate it and adjust it, the details after.",
                                ))
                                .size(12.)
                                .weak(),
                            )
                            .wrap(),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            if card_button(ui, tr("Ask for the simpler way"), true)
                                .on_hover_text(tr(
                                    "It stops after this step and then gets that request",
                                ))
                                .clicked()
                            {
                                choose(ui, Choice::Simpler(true));
                            }
                            if card_button(ui, tr("Let it go on"), false).clicked() {
                                choose(ui, Choice::Simpler(false));
                            }
                        });
                    });
            }
            // A step that asks first: a card with the answers while it waits, then one line.
            Entry::Asked {
                kind,
                detail,
                answer,
            } => {
                let visuals = ui.visuals().clone();
                let amber = visuals.warn_fg_color;
                let Some(answer) = answer else {
                    egui::Frame::new()
                        .fill(visuals.extreme_bg_color)
                        .stroke(egui::Stroke::new(1., amber.gamma_multiply(0.55)))
                        .corner_radius(6.)
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 10.;
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.;
                                let (tile, _) = ui.allocate_exact_size(
                                    egui::vec2(30., 30.),
                                    egui::Sense::hover(),
                                );
                                ui.painter()
                                    .rect_filled(tile, 4., amber.gamma_multiply(0.14));
                                super::icons::glyph(
                                    ui.painter(),
                                    egui::Rect::from_center_size(
                                        tile.center(),
                                        egui::vec2(16., 16.),
                                    ),
                                    match kind {
                                        Kind::Save | Kind::Export => super::icons::Icon::Export,
                                        _ => super::icons::Icon::Warning,
                                    },
                                    amber,
                                    1.4,
                                );
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    ui.label(egui::RichText::new(tr(kind.asking())).strong());
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(detail)
                                                .size(11.5)
                                                .monospace()
                                                .weak(),
                                        )
                                        .wrap(),
                                    );
                                    ui.label(
                                        egui::RichText::new(tr(match kind {
                                            Kind::Save | Kind::Export => {
                                                "Outside the project: Undo does not delete it."
                                            }
                                            _ => "Undo takes it back.",
                                        }))
                                        .size(12.)
                                        .weak(),
                                    );
                                });
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.;
                                if card_button(ui, tr("Allow"), true).clicked() {
                                    choose(ui, Choice::Permission(Answer::Allowed));
                                }
                                if card_button(ui, tr("Always in this project"), false)
                                    .on_hover_text(tr(
                                        "It stops asking for this kind of step in this project \
                                         until FashionCraft closes",
                                    ))
                                    .clicked()
                                {
                                    choose(ui, Choice::Permission(Answer::Always));
                                }
                                if card_button(ui, tr("No"), false).clicked() {
                                    choose(ui, Choice::Permission(Answer::Refused));
                                }
                            });
                        });
                    return;
                };
                let (mark, colour, said) = match answer {
                    Answer::Allowed => ("✓", Color32::from_rgb(0x7c, 0xc4, 0x7f), tr("Allowed")),
                    Answer::Always => (
                        "✓",
                        Color32::from_rgb(0x7c, 0xc4, 0x7f),
                        tr("Allowed in this project"),
                    ),
                    Answer::Refused => ("✗", visuals.weak_text_color(), tr("Not allowed")),
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(mark).color(colour).strong());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "{said}: {} · {detail}",
                                tr(kind.asking())
                            ))
                            .size(12.)
                            .color(colour),
                        )
                        .truncate(),
                    );
                });
            }
            Entry::Problem(text) => {
                egui::Frame::new()
                    .fill(ui.visuals().error_fg_color.gamma_multiply(0.12))
                    .corner_radius(6.)
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text)
                                    .small()
                                    .color(ui.visuals().error_fg_color),
                            )
                            .wrap(),
                        );
                    });
            }
        }
    }
}

/// The window's room below the main toolbar, where the Assistant's windows open and stay.
fn below_toolbar(ctx: &egui::Context) -> egui::Rect {
    let screen = ctx.content_rect();
    let top = ctx
        .data(|d| d.get_temp::<f32>(egui::Id::new(super::TOOLBAR_BOTTOM)))
        .unwrap_or(screen.top() + 40.)
        .clamp(screen.top(), screen.bottom() - 200.);
    egui::Rect::from_min_max(egui::pos2(screen.left(), top), screen.max)
}

/// A row of the Assistant's settings: its name in a column 130 points wide, then its controls.
fn settings_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(130., 22.), egui::Sense::hover());
        ui.painter().text(
            egui::pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.5),
            ui.visuals().weak_text_color(),
        );
        add(ui);
    });
}

/// A ring at `centre`: the track, and the share used in FashionCraft's colour (amber past
/// 85 %).
fn ring(ui: &egui::Ui, centre: egui::Pos2, radius: f32, width: f32, share: f32) {
    let painter = ui.painter();
    painter.circle_stroke(
        centre,
        radius,
        egui::Stroke::new(width, ui.visuals().widgets.inactive.bg_fill),
    );
    let share = share.clamp(0., 1.);
    if share > 0. {
        let colour = if share > 0.85 {
            ui.visuals().warn_fg_color
        } else {
            super::workspace::accent(ui.visuals())
        };
        let points: Vec<egui::Pos2> = (0..=48)
            .map(|k| {
                let a =
                    -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * share * k as f32 / 48.;
                centre + radius * egui::vec2(a.cos(), a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(points, egui::Stroke::new(width, colour)));
    }
}

/// One of the new chat's requests: an icon and its words, on a sunken row 44 points high.
fn suggestion_button(ui: &mut egui::Ui, icon: super::icons::Icon, text: &str) -> egui::Response {
    let visuals = ui.visuals().clone();
    let width = ui.available_width();
    let galley = ui.painter().layout(
        text.to_owned(),
        egui::FontId::proportional(13.),
        visuals.text_color(),
        width - 48.,
    );
    let height = (galley.size().y + 16.).max(44.);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let stroke = if response.hovered() {
        visuals.widgets.inactive.bg_stroke
    } else {
        visuals.widgets.noninteractive.bg_stroke
    };
    ui.painter().rect(
        rect,
        6.,
        visuals.extreme_bg_color,
        stroke,
        egui::StrokeKind::Inside,
    );
    let mark = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 20., rect.center().y),
        egui::vec2(16., 16.),
    );
    super::icons::glyph(
        ui.painter(),
        mark,
        icon,
        super::workspace::accent(&visuals),
        1.3,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 38., rect.center().y - galley.size().y / 2.),
        galley,
        visuals.text_color(),
    );
    response
}

/// Remembers a click in the chat for the window to act on once the chat is drawn.
fn choose(ui: &egui::Ui, choice: Choice) {
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(CHOICE), choice));
}

/// A card's button, 30 points high: filled in FashionCraft's colour for the answer it
/// suggests, else outlined.
fn card_button(ui: &mut egui::Ui, label: &str, filled: bool) -> egui::Response {
    let accent = super::workspace::accent(ui.visuals());
    let text = egui::RichText::new(label).size(12.5);
    let button = if filled {
        egui::Button::new(
            text.strong()
                .color(super::workspace::on_accent(ui.visuals())),
        )
        .fill(accent)
        .stroke(egui::Stroke::NONE)
    } else {
        egui::Button::new(text)
            .fill(Color32::TRANSPARENT)
            .stroke(ui.visuals().widgets.inactive.bg_stroke)
    };
    ui.add(button.corner_radius(3.).min_size(egui::vec2(0., 30.)))
}

/// A button without a frame: an icon and a label in the muted colour, brighter on hover (the
/// message box's Attach).
fn ghost_button(ui: &mut egui::Ui, icon: super::icons::Icon, label: &str) -> egui::Response {
    let weak = ui.visuals().weak_text_color();
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::proportional(12.), weak);
    let size = egui::vec2(8. + 14. + 5. + galley.size().x + 8., 28.);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let ink = if response.hovered() {
        ui.painter()
            .rect_filled(rect, 3., ui.visuals().widgets.hovered.weak_bg_fill);
        ui.visuals().text_color()
    } else {
        weak
    };
    let mark = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 15., rect.center().y),
        egui::vec2(14., 14.),
    );
    super::icons::glyph(ui.painter(), mark, icon, ink, 1.3);
    ui.painter().galley_with_override_text_color(
        egui::pos2(mark.right() + 5., rect.center().y - galley.size().y / 2.),
        galley,
        ink,
    );
    response
}

/// A button with a thin outline: an icon and a label (Stop while the assistant works).
fn outline_button(ui: &mut egui::Ui, icon: super::icons::Icon, label: &str) -> egui::Response {
    let ink = ui.visuals().text_color();
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::proportional(12.5), ink);
    let size = egui::vec2(12. + 12. + 6. + galley.size().x + 12., 28.);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 3., ui.visuals().widgets.hovered.weak_bg_fill);
    }
    ui.painter().rect_stroke(
        rect.shrink(0.5),
        3.,
        ui.visuals().widgets.inactive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let mark = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 18., rect.center().y),
        egui::vec2(12., 12.),
    );
    super::icons::glyph(ui.painter(), mark, icon, ink, 1.3);
    ui.painter().galley_with_override_text_color(
        egui::pos2(mark.right() + 6., rect.center().y - galley.size().y / 2.),
        galley,
        ink,
    );
    response
}

/// The message written while the assistant works, above the box's field: it goes when the
/// turn ends. Returns whether its × was pressed.
fn queued_row(ui: &mut egui::Ui, lang: i18n::Language, next: &str) -> bool {
    let mut take_back = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        ui.label(
            egui::RichText::new(i18n::tr(lang, "Next, when this ends:"))
                .size(11.5)
                .weak(),
        );
        let first: String = next.lines().next().unwrap_or("").to_owned();
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - 24.);
            ui.add(egui::Label::new(egui::RichText::new(first).size(11.5)).truncate());
        });
        let (rect, x) = ui.allocate_exact_size(egui::vec2(18., 18.), egui::Sense::click());
        let ink = if x.hovered() {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let r = rect.shrink(5.);
        let stroke = egui::Stroke::new(1.5, ink);
        ui.painter()
            .line_segment([r.left_top(), r.right_bottom()], stroke);
        ui.painter()
            .line_segment([r.right_top(), r.left_bottom()], stroke);
        take_back = x
            .on_hover_text(i18n::tr(lang, "Take it back into the box"))
            .clicked();
    });
    take_back
}

/// "This piece: left sleeve", or "These pieces: …" with the first three names.
fn piece_chip_label(lang: i18n::Language, names: &[String]) -> String {
    match names {
        [one] => format!("{}: {one}", i18n::tr(lang, "This piece")),
        _ => {
            let mut shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            if names.len() > 3 {
                shown.push_str(&format!(" +{}", names.len() - 3));
            }
            format!("{}: {shown}", i18n::tr(lang, "These pieces"))
        }
    }
}

/// A piece chip, in FashionCraft's colour: on the message box with an × that takes it off
/// (the returned response), or in the chat above a sent message (`None` there).
fn piece_chip(ui: &mut egui::Ui, lang: i18n::Language, label: &str) -> Option<egui::Response> {
    let accent = super::workspace::accent(ui.visuals());
    let mut removed = None;
    let removable = ui.layout().horizontal_align() != egui::Align::Max;
    egui::Frame::new()
        .fill(accent.gamma_multiply(0.16))
        .stroke(egui::Stroke::new(1., accent.gamma_multiply(0.45)))
        .corner_radius(3.)
        .inner_margin(egui::Margin {
            left: 8,
            right: if removable { 2 } else { 8 },
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.set_height(24.);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                let icon = |ui: &mut egui::Ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
                    super::icons::glyph(ui.painter(), rect, super::icons::Icon::Piece, accent, 1.3);
                };
                // In the chat the row runs from the right: the icon still comes first.
                if ui.layout().prefer_right_to_left() {
                    ui.label(egui::RichText::new(label).size(11.5));
                    icon(ui);
                } else {
                    icon(ui);
                    ui.label(egui::RichText::new(label).size(11.5));
                }
                if removable {
                    let (rect, x) =
                        ui.allocate_exact_size(egui::vec2(18., 18.), egui::Sense::click());
                    let ink = if x.hovered() {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    let r = rect.shrink(5.);
                    let stroke = egui::Stroke::new(1.5, ink);
                    ui.painter()
                        .line_segment([r.left_top(), r.right_bottom()], stroke);
                    ui.painter()
                        .line_segment([r.right_top(), r.left_bottom()], stroke);
                    removed =
                        Some(x.on_hover_text(i18n::tr(lang, "Take the piece off the message")));
                }
            });
        });
    removed
}

/// The plan the model showed (its latest plan call): each step ticked when done, the next
/// one marked while the turn runs, and how many are done.
fn plan_card(ui: &mut egui::Ui, lang: i18n::Language, plan: &Value, running: bool) {
    let steps: Vec<&str> = plan["steps"]
        .as_array()
        .map(|s| s.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if steps.is_empty() {
        return;
    }
    let done = (plan["done"].as_u64().unwrap_or(0) as usize).min(steps.len());
    let visuals = ui.visuals().clone();
    let green = Color32::from_rgb(0x7c, 0xc4, 0x7f);
    egui::Frame::new()
        .fill(visuals.extreme_bg_color)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .corner_radius(6.)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(i18n::tr(lang, "Plan"))
                        .size(11.5)
                        .strong()
                        .weak(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let all = done == steps.len();
                    let text = if all {
                        format!(
                            "{done} {} {} {}",
                            i18n::tr(lang, "of"),
                            steps.len(),
                            i18n::tr(lang, "done")
                        )
                    } else {
                        format!("{done} {} {}", i18n::tr(lang, "of"), steps.len())
                    };
                    ui.label(egui::RichText::new(text).size(11.5).color(if all {
                        green
                    } else {
                        visuals.weak_text_color()
                    }));
                });
            });
            for (k, step) in steps.iter().enumerate() {
                ui.horizontal(|ui| {
                    if k < done {
                        ui.label(egui::RichText::new("✓").color(green).strong());
                        ui.add(egui::Label::new(*step).wrap());
                    } else if k == done && running {
                        ui.add(
                            egui::Spinner::new()
                                .size(11.)
                                .color(super::workspace::accent(&visuals)),
                        );
                        ui.add(egui::Label::new(egui::RichText::new(*step).strong()).wrap());
                    } else {
                        ui.label(egui::RichText::new("○").weak());
                        ui.add(egui::Label::new(egui::RichText::new(*step).weak()).wrap());
                    }
                });
            }
        });
}

/// One of check_garment's problems as the check card says it: short, with the piece's name,
/// the common kinds in the interface's language ("Strained 14.6 %: panel_1 middle left near
/// armhole-left, 129 cm up (…)" is "Tensión 14,6 % en camisa delantero").
fn short_problem(
    lang: i18n::Language,
    problem: &str,
    piece_name: &dyn Fn(&str) -> String,
) -> String {
    let tr = |t| i18n::tr(lang, t);
    let number = |n: &str| {
        if lang == i18n::Language::Spanish {
            n.replace('.', ",")
        } else {
            n.to_owned()
        }
    };
    // The piece: the first word of the place, a piece's id.
    let piece = |rest: &str| {
        let id = rest.split_whitespace().next().unwrap_or("");
        piece_name(id.trim_end_matches(','))
    };
    if let Some(rest) = problem.strip_prefix("Strained ")
        && let Some((share, place)) = rest.split_once(" %: ")
    {
        return format!(
            "{} {} % {} {}",
            tr("Strain"),
            number(share),
            tr("on"),
            piece(place)
        );
    }
    if let Some(rest) = problem.strip_prefix("Tight: ")
        && let Some((kpa, place)) = rest.split_once(" kPa on the body at ")
    {
        return format!(
            "{} {} kPa {} {}",
            tr("Tight:"),
            number(kpa),
            tr("on"),
            piece(place)
        );
    }
    if problem.starts_with("Still moving") {
        return tr("Still moving: simulate longer").to_owned();
    }
    let short: String = problem.chars().take(60).collect();
    if problem.chars().count() > 60 {
        format!("{short}…")
    } else {
        short
    }
}

/// The check after simulating, when the answer ran check_garment: its last picture of the
/// garment (from the check's view, the camera or a screenshot) beside the results: seams
/// closed, nothing inside the body, and each other problem.
fn check_card(ui: &mut egui::Ui, lang: i18n::Language, answer: &[Entry]) {
    let Some((text, names)) = answer.iter().rev().find_map(|e| match e {
        Entry::Tool {
            name,
            outcome: Some((false, text)),
            names,
            ..
        } if name == "check_garment" => Some((text, names)),
        _ => None,
    }) else {
        return;
    };
    let piece_name = |id: &str| {
        names
            .iter()
            .find(|(known, _)| known == id)
            .map_or_else(|| id.to_owned(), |(_, name)| name.clone())
    };
    let Some(report) = text
        .find('{')
        .zip(text.rfind('}'))
        .and_then(|(a, b)| serde_json::from_str::<Value>(&text[a..=b]).ok())
    else {
        return;
    };
    let picture = answer.iter().rev().find_map(|e| match e {
        Entry::Tool { pictures, .. } => pictures.last(),
        _ => None,
    });
    let visuals = ui.visuals().clone();
    let green = Color32::from_rgb(0x7c, 0xc4, 0x7f);
    let amber = visuals.warn_fg_color;
    let total = report["seams"]["total"].as_u64().unwrap_or(0);
    let open = report["seams"]["open"]
        .as_u64()
        .or_else(|| report["seams"]["open"].as_array().map(|a| a.len() as u64))
        .unwrap_or(0);
    let problems: Vec<&str> = report["problems"]
        .as_array()
        .map(|p| p.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut lines: Vec<(bool, String)> = Vec::new();
    if total > 0 {
        lines.push((
            open == 0,
            format!(
                "{} {} {total} {}",
                total - open.min(total),
                i18n::tr(lang, "of"),
                i18n::tr(lang, "seams closed")
            ),
        ));
    }
    let inside = problems.iter().any(|p| p.contains("inside the body"));
    if !inside {
        lines.push((true, i18n::tr(lang, "Nothing inside the body").to_owned()));
    }
    // The first three problems; the rest are in the steps (check_garment's result).
    let others: Vec<&&str> = problems
        .iter()
        .filter(|p| !p.starts_with("Seam "))
        .collect();
    for p in others.iter().take(3) {
        lines.push((false, short_problem(lang, p, &piece_name)));
    }
    let more = others.len().saturating_sub(3);
    egui::Frame::new()
        .fill(visuals.extreme_bg_color)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .corner_radius(6.)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if let Some(texture) = picture {
                    ui.add(
                        egui::Image::new(texture)
                            .max_size(egui::vec2(112., 140.))
                            .corner_radius(4.),
                    );
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.;
                    ui.label(
                        egui::RichText::new(i18n::tr(lang, "Review after simulating"))
                            .size(11.5)
                            .strong()
                            .weak(),
                    );
                    for (good, line) in &lines {
                        ui.horizontal(|ui| {
                            let colour = if *good { green } else { amber };
                            ui.label(
                                egui::RichText::new(if *good { "✓" } else { "⚠" }).color(colour),
                            );
                            ui.add(
                                egui::Label::new(egui::RichText::new(line).size(12.).color(colour))
                                    .wrap(),
                            );
                        });
                    }
                    if more > 0 {
                        ui.label(
                            egui::RichText::new(format!(
                                "+{more} {}",
                                i18n::tr(lang, "more in the steps")
                            ))
                            .size(11.5)
                            .weak(),
                        );
                    }
                });
            });
        });
}

/// What a desktop clipboard tool found: files copied in the file manager, or a picture's
/// bytes (PNG, JPEG…).
#[derive(Debug, PartialEq)]
enum Clip {
    Files(Vec<PathBuf>),
    Image(Vec<u8>),
}

/// The clipboard through the desktop's own tool, for Linux: `wl-paste` under Wayland, `xclip`
/// under X11. Files (text/uri-list) first, then a picture (PNG first). `run` runs a command
/// line and gives its output; None when the tool is missing, fails or has nothing.
fn clip_by_command(wayland: bool, run: &mut dyn FnMut(&[&str]) -> Option<Vec<u8>>) -> Option<Clip> {
    let get = |kind: &str| -> Vec<String> {
        if wayland {
            ["wl-paste", "--no-newline", "--type", kind]
                .map(String::from)
                .to_vec()
        } else {
            ["xclip", "-selection", "clipboard", "-t", kind, "-o"]
                .map(String::from)
                .to_vec()
        }
    };
    let listed = if wayland {
        run(&["wl-paste", "--list-types"])?
    } else {
        run(&["xclip", "-selection", "clipboard", "-t", "TARGETS", "-o"])?
    };
    let listed = String::from_utf8_lossy(&listed).into_owned();
    let kinds: Vec<&str> = listed.lines().map(str::trim).collect();
    let mut fetch = |kind: &str| {
        let args = get(kind);
        run(&args.iter().map(String::as_str).collect::<Vec<_>>()).filter(|b| !b.is_empty())
    };
    if kinds.contains(&"text/uri-list")
        && let Some(list) = fetch("text/uri-list")
    {
        let files = file_uris(&String::from_utf8_lossy(&list));
        if !files.is_empty() {
            return Some(Clip::Files(files));
        }
    }
    let picture = kinds
        .iter()
        .find(|k| **k == "image/png")
        .or_else(|| kinds.iter().find(|k| k.starts_with("image/")))?;
    fetch(picture).map(Clip::Image)
}

/// The local files a text/uri-list names (file:// URIs, percent-escapes decoded).
fn file_uris(list: &str) -> Vec<PathBuf> {
    list.lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("file://"))
        // file://host/path: a local file's host is empty or localhost.
        .map(|rest| rest.strip_prefix("localhost").unwrap_or(rest))
        .map(|path| {
            let bytes = path.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut i = 0;
            while i < bytes.len() {
                let hex = |b: u8| (b as char).to_digit(16);
                match (bytes[i], bytes.get(i + 1), bytes.get(i + 2)) {
                    (b'%', Some(a), Some(b)) if hex(*a).is_some() && hex(*b).is_some() => {
                        out.push((hex(*a).unwrap() * 16 + hex(*b).unwrap()) as u8);
                        i += 3;
                    }
                    (b, ..) => {
                        out.push(b);
                        i += 1;
                    }
                }
            }
            PathBuf::from(String::from_utf8_lossy(&out).into_owned())
        })
        .collect()
}

/// Runs a clipboard tool for at most 2 seconds; its output when it succeeds.
fn run_clipboard_tool(args: &[&str]) -> Option<Vec<u8>> {
    use std::io::Read;
    let (program, rest) = args.split_first()?;
    let mut child = std::process::Command::new(program)
        .args(rest)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, read) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = send.send(stdout.read_to_end(&mut bytes).map(|_| bytes));
    });
    let bytes = read.recv_timeout(std::time::Duration::from_secs(2));
    if bytes.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    bytes.ok()?.ok().filter(|_| status.success())
}

/// Whether this frame's input asks for a paste the Assistant should look at for pictures and
/// files. A text paste does ([`egui::Event::Paste`]). On Linux and Windows egui-winit makes
/// Ctrl+V (Shift+Insert on Windows, a Paste key) a text paste only when the clipboard holds
/// text, and swallows the key press, so a clipboard with only a picture or files gives nothing
/// but the key's release: that release asks too, unless a text paste came with its press
/// (`text_pasted`). On macOS the AppKit key monitor tells instead ([`super::native_menu`]).
fn paste_asked(events: &[egui::Event], text_pasted: &mut bool, mac: bool) -> bool {
    let pasted = events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
    *text_pasted |= pasted;
    if mac {
        return pasted;
    }
    let paste_key = |key: egui::Key, modifiers: egui::Modifiers| {
        (key == egui::Key::V && modifiers.command)
            || key == egui::Key::Paste
            || (cfg!(windows) && key == egui::Key::Insert && modifiers.shift)
    };
    let released: Vec<(egui::Key, egui::Modifiers)> = events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Key {
                key,
                pressed: false,
                modifiers,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        })
        .collect();
    let asked = released.iter().any(|&(k, m)| paste_key(k, m));
    // The key's release ends this paste either way, even with Ctrl let go first.
    let ended = asked
        || released
            .iter()
            .any(|&(k, _)| matches!(k, egui::Key::V | egui::Key::Insert));
    let by_text = ended && std::mem::take(text_pasted);
    pasted || (asked && !by_text)
}

#[cfg(test)]
mod tests {
    use super::tidy;

    #[test]
    fn the_transcript_marks_have_glyphs() {
        let ctx = eframe::egui::Context::default();
        super::workspace::style(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        for mark in ["✓", "✗", "…", "•"] {
            let font = eframe::egui::FontId::proportional(13.);
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&font, mark)),
                "{mark} has no glyph"
            );
        }
    }

    #[test]
    fn linux_clipboard_tools_give_files_first_then_a_picture() {
        use super::{Clip, clip_by_command, file_uris};
        use std::path::PathBuf;
        // A fake wl-paste / xclip: what the clipboard offers, and each kind's bytes.
        let clipboard = |offers: &'static [(&'static str, &'static [u8])]| {
            move |args: &[&str]| -> Option<Vec<u8>> {
                let asked = args.join(" ");
                if asked.contains("--list-types") || asked.contains("TARGETS") {
                    return Some(
                        offers
                            .iter()
                            .map(|(k, _)| *k)
                            .collect::<Vec<_>>()
                            .join("\n")
                            .into_bytes(),
                    );
                }
                offers
                    .iter()
                    .find(|(k, _)| asked.contains(&format!(" {k}")))
                    .map(|(_, b)| b.to_vec())
            }
        };
        let png: &[u8] = b"\x89PNG...";
        for wayland in [true, false] {
            let mut picture = clipboard(&[("text/html", b"<img>"), ("image/png", b"\x89PNG...")]);
            assert_eq!(
                clip_by_command(wayland, &mut picture),
                Some(Clip::Image(png.to_vec()))
            );
            let mut files = clipboard(&[
                ("text/uri-list", b"# copied\nfile:///home/ana/Fotos/vestido%20azul.jpg\nfile://localhost/tmp/patr\xc3\xb3n.dxf\n"),
                ("text/plain", b"/home/ana/Fotos/vestido azul.jpg"),
            ]);
            assert_eq!(
                clip_by_command(wayland, &mut files),
                Some(Clip::Files(vec![
                    PathBuf::from("/home/ana/Fotos/vestido azul.jpg"),
                    PathBuf::from("/tmp/patrón.dxf")
                ]))
            );
            let mut text = clipboard(&[("text/plain", b"hola")]);
            assert_eq!(clip_by_command(wayland, &mut text), None);
            // No tool, or nothing copied.
            assert_eq!(clip_by_command(wayland, &mut |_: &[&str]| None), None);
            let mut jpeg = clipboard(&[("image/jpeg", b"\xff\xd8")]);
            assert_eq!(
                clip_by_command(wayland, &mut jpeg),
                Some(Clip::Image(b"\xff\xd8".to_vec()))
            );
        }
        assert_eq!(
            file_uris("https://x.org/a.png\nfile:///a%2Fb"),
            vec![PathBuf::from("/a/b")]
        );
    }

    #[test]
    fn ctrl_v_with_a_picture_or_files_is_seen_on_linux_and_windows() {
        use eframe::egui::{Event, Key, Modifiers};
        let release = |modifiers| Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed: false,
            repeat: false,
            modifiers,
        };
        let text = || Event::Paste("a.png".into());
        let mut seen = false;
        // Only a picture on the clipboard: the press gives nothing, the release asks.
        assert!(super::paste_asked(
            &[release(Modifiers::COMMAND)],
            &mut seen,
            false
        ));
        // Text: the paste asks once, its release does not ask again (same frame or the next).
        assert!(super::paste_asked(&[text()], &mut seen, false));
        assert!(!super::paste_asked(
            &[release(Modifiers::COMMAND)],
            &mut seen,
            false
        ));
        assert!(super::paste_asked(
            &[text(), release(Modifiers::COMMAND)],
            &mut seen,
            false
        ));
        assert!(!seen);
        // A V typed without Ctrl, or any key on macOS (its key monitor tells), asks nothing.
        assert!(!super::paste_asked(
            &[release(Modifiers::NONE)],
            &mut seen,
            false
        ));
        assert!(!super::paste_asked(
            &[release(Modifiers::COMMAND)],
            &mut seen,
            true
        ));
        // Ctrl let go before V after a text paste: the next picture paste still asks.
        let mut seen = false;
        assert!(super::paste_asked(&[text()], &mut seen, false));
        assert!(!super::paste_asked(
            &[release(Modifiers::NONE)],
            &mut seen,
            false
        ));
        assert!(super::paste_asked(
            &[release(Modifiers::COMMAND)],
            &mut seen,
            false
        ));
    }

    #[test]
    fn what_leaves_the_project_asks_first_by_default() {
        use super::Kind;
        use super::settings::{Permission, Permissions};
        use serde_json::json;
        let p = Permissions::default();
        assert_eq!(
            Kind::of("save_project", &json!({})).permission(&p),
            Permission::Ask
        );
        assert_eq!(
            Kind::of("export_garment", &json!({})).permission(&p),
            Permission::Ask
        );
        assert_eq!(
            Kind::of("render", &json!({})).permission(&p),
            Permission::Ask
        );
        assert_eq!(
            Kind::of("draft_garment", &json!({})).permission(&p),
            Permission::Free
        );
        assert_eq!(
            Kind::of("simulate", &json!({})).permission(&p),
            Permission::Free
        );
        // Looking never asks, whatever the settings.
        let never = Permissions {
            edit: Permission::Never,
            simulate: Permission::Never,
            read: Permission::Never,
            save: Permission::Never,
            export: Permission::Never,
        };
        assert_eq!(
            Kind::of("scene_summary", &json!({})).permission(&never),
            Permission::Free
        );
        assert_eq!(
            Kind::of("plan", &json!({})).permission(&never),
            Permission::Free
        );
        assert_eq!(
            Kind::of("sew", &json!({})).permission(&never),
            Permission::Never
        );
        // Tools that change the project are edits, even from a "window" tool: measure_fabric
        // gives pieces a fabric; points_of_measure changes the size chart unless it lists.
        assert_eq!(Kind::of("measure_fabric", &json!({})), Kind::Edit);
        assert_eq!(Kind::of("points_of_measure", &json!({})), Kind::Look);
        assert_eq!(
            Kind::of("points_of_measure", &json!({"action": "list"})),
            Kind::Look
        );
        for action in ["add", "remove", "set_tolerance"] {
            assert_eq!(
                Kind::of("points_of_measure", &json!({"action": action})),
                Kind::Edit
            );
        }
        assert_eq!(
            Kind::of("measure_fabric", &json!({})).permission(&never),
            Permission::Never
        );
    }

    #[test]
    fn files_without_words_are_sent_in_the_persons_language() {
        use super::i18n::Language;
        let spanish = "Mira los archivos adjuntos.";
        let english = "Look at the attached files.";
        // The person's earlier words win over the window's language.
        assert_eq!(
            super::files_only_text(&["crea un camisón"], Language::English),
            spanish
        );
        assert_eq!(
            super::files_only_text(
                &["Make the dress longer, with a slit at the back"],
                Language::Spanish
            ),
            english
        );
        // Nothing to tell from: the window's language. FashionCraft's own words tell nothing.
        assert_eq!(super::files_only_text(&[], Language::Spanish), spanish);
        assert_eq!(
            super::files_only_text(&[english, "ok"], Language::Spanish),
            spanish
        );
    }

    #[test]
    fn an_asked_step_shows_the_file_it_writes() {
        use serde_json::json;
        let saved = super::asked_detail("save_project", &json!({"name": "falda"})).unwrap();
        assert!(saved.ends_with("falda.json"), "{saved}");
        let replaced =
            super::asked_detail("save_project", &json!({"name": "falda", "overwrite": true}))
                .unwrap();
        assert!(replaced.ends_with("falda.json (replaces a file of that name)"));
        let exported = super::asked_detail(
            "export_garment",
            &json!({"name": "camisa", "format": "glb"}),
        )
        .unwrap();
        assert!(exported.ends_with("camisa.glb"), "{exported}");
        assert_eq!(super::asked_detail("sew", &json!({"seam": "s1"})), None);
    }

    #[test]
    fn piece_chips_name_one_piece_or_the_first_three() {
        use super::{i18n::Language, piece_chip_label};
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let es = Language::Spanish;
        assert_eq!(
            piece_chip_label(es, &names(&["manga izquierda"])),
            "Esta pieza: manga izquierda"
        );
        assert_eq!(
            piece_chip_label(es, &names(&["a", "b", "c", "d", "e"])),
            "Estas piezas: a, b, c +2"
        );
    }

    #[test]
    fn check_problems_read_short_with_the_piece_name() {
        use super::{i18n::Language, short_problem};
        let name = |id: &str| {
            if id == "panel_1" {
                "shirt front".to_owned()
            } else {
                id.to_owned()
            }
        };
        let es = |p: &str| short_problem(Language::Spanish, p, &name);
        assert_eq!(
            es(
                "Strained 14.6 %: panel_1 middle left near armhole-left, 129 cm up (1.2 % of the piece over 8 %)"
            ),
            "Tensión 14,6 % en shirt front"
        );
        assert_eq!(
            es("Tight: 6.4 kPa on the body at panel_1 top right near armhole-right, 144 cm up"),
            "Aprieta 6,4 kPa en shirt front"
        );
        assert_eq!(
            es("Still moving (16.0 cm/s on average): simulate longer"),
            "Aún se mueve: simula más"
        );
        let long = "x".repeat(80);
        assert_eq!(es(&long).chars().count(), 61);
        assert_eq!(
            short_problem(Language::English, "Strained 9.0 %: panel_2 top", &name),
            "Strain 9.0 % on panel_2"
        );
    }

    #[test]
    fn step_details_read_as_values() {
        use super::i18n::Language::{English, Spanish};
        use serde_json::json;
        let names = |id: &str| (id == "panel_1").then(|| "bodice front".to_owned());
        let en = |v: serde_json::Value| super::step_detail(&v, English, &names);
        let es = |v: serde_json::Value| super::step_detail(&v, Spanish, &names);
        assert_eq!(en(json!({})), "");
        assert_eq!(en(json!({"kind": "shirt"})), "a shirt");
        assert_eq!(
            es(json!({"from_avatar": true, "kind": "dress"})),
            "un vestido · a las medidas del avatar"
        );
        assert_eq!(es(json!({"rgb": [242, 234, 218]})), "marfil");
        assert_eq!(en(json!({"preset": "silk"})), "Light silk");
        assert_eq!(en(json!({"seconds": 8.0})), "8 s");
        assert_eq!(es(json!({"width_cm": 2.5})), "2,5 cm");
        assert_eq!(
            en(json!({"pieces": ["panel_1", "panel_2"], "rgb": [20, 20, 20]})),
            "bodice front, panel_2 · black"
        );
        assert_eq!(
            en(json!({"name": "skirt", "points_cm": [[0, 0], [10, 0], [10, 20]]})),
            "skirt · 3 points"
        );
        assert_eq!(
            en(
                json!({"a": [{"piece": "panel_1", "segment": "edge_2"}], "b": [{"piece": "panel_2", "segment": "edge_4"}], "ease": true})
            ),
            "bodice front edge_2 · panel_2 edge_4"
        );
    }

    #[test]
    fn markdown_marks_are_tidied() {
        assert_eq!(
            tidy("## Done\n**Denim** skirt:\n- waist 70 cm\n  * hip 102 cm"),
            "Done\nDenim skirt:\n• waist 70 cm\n  • hip 102 cm"
        );
    }
}
