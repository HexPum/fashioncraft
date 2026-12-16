# AI agents and the Assistant

AI can work in FashionCraft in two ways:

- **The Assistant** (Window › Assistant): a chat inside FashionCraft. You pick the model: Claude,
  ChatGPT, Gemini or a model running on your own computer.
- **MCP**: AI apps that speak the Model Context Protocol work in FashionCraft from outside. These
  include Claude Desktop, Claude Code, Cursor, LM Studio and ArtCraft's AI gateway.

Both use the same tools, listed [below](#the-tools), and the same instructions (`SYSTEM_PROMPT` in
`src/assistant.rs`, which the MCP server also sends as its instructions). The tools work in the
open window, where you see every change as it happens. Every pattern edit goes through the same
undoable commands as the menus, so Edit › Undo takes it back. The tools save, export and render
only into your `Documents/FashionCraft` folder, and they never open file dialogs.

## The Assistant

Open the Assistant (its toolbar button, or **Window › Assistant**) and press the settings icon in
its header. **Connection** sets it up:

| Provider | Model | Address | Key |
|---|---|---|---|
| Claude (Anthropic) | `claude-opus-5-5` unless you type another | `https://api.anthropic.com/v1` | An API key from the Claude Console, or `ANTHROPIC_API_KEY` |
| Claude (Claude Code CLI) | Leave blank for the Claude Code default, or enter a model | Detected on this computer | Your Claude Code login |
| ChatGPT (OpenAI) | The model name, as OpenAI lists it | `https://api.openai.com/v1` | An OpenAI API key, or `OPENAI_API_KEY` |
| ChatGPT (Codex CLI) | Leave blank for the default from Codex, or enter a model | Detected on this computer | Sign in with ChatGPT using `codex login` |
| Gemini (Google) | The model name, as Google lists it | Google's OpenAI-compatible address | A Gemini API key, or `GEMINI_API_KEY` |
| Gemini (Gemini CLI) | Leave blank for the Gemini CLI default, or enter a model | Detected on this computer | Your Gemini CLI login |
| Antigravity (Google CLI) | Leave blank for the Antigravity default, or enter a model | Detected on this computer | Your Antigravity CLI (`agy`) login |
| Local model | The name your server shows, for example `ollama list` | `http://localhost:11434/v1` (Ollama); LM Studio uses `http://localhost:1234/v1` | None |

Leave the address empty to use the one shown. Any service with OpenAI's chat-completions API works
as "Local model" or "ChatGPT" with its own address.

**Keys.** A key you paste is saved in the macOS keychain or the Windows credential manager. On
Linux it goes to a file in FashionCraft's session folder that only your user can read. Keys are
never written to the preferences file. **Forget it** removes a saved key. When no key is saved, the
provider's environment variable is used.

**Privacy and cost.** Your messages, the scene summary and the screenshots the model asks for go to
the provider you pick. API-key connections use the provider’s API billing. A local model keeps everything
on your computer.

**Claude through Claude Code.** Select **Claude (Claude Code CLI)** in Connection. Sign in to Claude Code with `claude auth login` if prompted. On macOS the app detects the Claude Code executable installed by Claude Desktop, including when Finder has a different PATH from Terminal. Set `FASHIONCRAFT_CLAUDE` to select a particular executable. The assistant passes chat history and requested screenshots to Claude Code and runs the requested garment tools in the open editor. External MCP access can stay off. FashionCraft's system prompt goes as Claude Code's own (`--system-prompt`), and the conversation as one content block per message after a block with the tool list, each screenshot after the message that brought it: the blocks of one request come again unchanged at the start of the next, so Claude Code's prompt cache keeps them (a single growing block never matched: about 11 % of the input was cached). Replaying the user's dress job with a stand-in, 74 % of what each request sends repeats the last one.

**ChatGPT through Codex CLI.** Choose **ChatGPT (Codex CLI)** under Connection. The panel starts
Codex in the background and sends the chat, available garment tools and any requested screenshots
to OpenAI using the CLI's ChatGPT login. Each tool result returns to the same visible chat. This
mode works with external MCP access turned off. Codex gets the conversation as the plain-text
transcript Antigravity gets, after instructions that say FashionCraft's tools are available only
through its structured reply (the `tool` and `arguments` fields), never as native tool calls,
and that list their names; its `--output-schema` makes `tool` one of the declared tool names or
`""` (OpenAI structured outputs take enums). Given the raw JSON request, Codex had taken the
tools for native functions it lacked ("No puedo acceder a las herramientas de FashionCraft en
este turno"). When a final answer still says the tools are out of reach, Codex's own event log
goes into the conversation's log (`cli_log`). It uses a recent Codex CLI with structured output
and ephemeral execution. On macOS it also detects the CLI bundled with ChatGPT. To select another
installation, set `FASHIONCRAFT_CODEX` to the executable path. Stop cancels the current model
request; garment edits already applied can be undone in the editor.

**Gemini through Gemini CLI.** Select **Gemini (Gemini CLI)** under Connection. The assistant runs
`gemini` in read-only headless mode (`--approval-mode plan --skip-trust --output-format json`) with
your existing Gemini CLI login and passes requested screenshots as temporary files (`@view-N.png`).
Set `FASHIONCRAFT_GEMINI` to pick a specific executable. External MCP access can stay off.

**Google Antigravity through Antigravity CLI (`agy`).** Select **Antigravity (Google CLI)** under
Connection. The assistant runs `agy` in sandboxed headless streaming mode with `--json-schema`
structured output using your existing Antigravity login, and passes requested screenshots in the
isolated working directory. Run `agy models` to see available model IDs, or leave Model blank for
your default. Set `FASHIONCRAFT_ANTIGRAVITY` to pick a specific executable. External MCP access can
stay off. Each step is a new `agy` run that keeps and caches nothing from the last, so it gets the
conversation as plain text (the system message, one line per tool, then each call and result)
rather than the JSON request, with superseded verbose read-only tool results (`scene_summary`,
`piece_detail`, `more_tools`, full `check_garment` details) from older turns compacted to one-line
digests while keeping the newest state per piece/scene and recent tool turns intact (shared with
Codex CLI). An argument that is an object, or
a list of objects, shows its fields (`side: array of {from_cm?: number, piece: string, …}`). A turn's first step (the plan) uses
Antigravity's usual reasoning effort and the steps after it `--effort medium`; a small request
asks for low, as with the other CLIs.

**Using it.** **Assistant** in the main toolbar (or the right-hand dock rail, [dock layout](ux-dock.md)) opens and closes it as a pinned drawer panel, rail flyout or floating window; while it is folded, a fuchsia
dot on the button's vicuña means it is thinking or working and an amber one that it waits for you.

Each spawned CLI run (`claude`, `codex`, `gemini`, `agy`) isolates its working directory and temporary-folder environment (`TMPDIR` on Unix; `TEMP`/`TMP` on Windows) inside a verified temporary directory created through `fashioncraft::document::temp_dir` (which falls back to `/tmp` on Unix if an inherited `TMPDIR` disappeared after launch), preventing `os error 2` failures in long-running desktop sessions.

**Vicu.** The Assistant's mascot, a vicuña on a dark tile, stands in the toolbar button, the
window's header, the new chat (a large portrait) and over each answer, under the name Vicu. A ring
round it tells what the Assistant is doing: none while idle; a thin fuchsia ring that breathes
while it waits for the model (thinking; large, the far ear flicks now and then); a fuchsia stitch
that runs round while a step or a simulation runs (working); a still amber ring, ears up, while it
waits for you. Only the answer in progress shows it. With the system's reduce-motion setting
(macOS Accessibility › Display, Windows "Show animations", GNOME animations;
`FASHIONCRAFT_REDUCE_MOTION=1` or `=0` overrides it) the rings stand still and nothing redraws
for them; idle and waiting never redraw. Drawing and animation: `src/atelier/vicu.rs`; artwork:
`assets/branding/vicu/`. Type a request and
press Enter; Shift+Enter starts a new line. The header shows who answers, the model (a menu of
that provider's models), what the conversation has used, and copy, settings and new chat. Each
answer folds the tools it ran into one line ("5 steps in the project · 3 min 20 s", the whole
turn's time, the model's thinking included) that opens to each step with its result and
screenshots, the details in words (pieces and fabrics by name, colours by name, "6 points" for an
outline); a plan the model shows (the `plan` tool, which it calls again as steps finish; after 8 steps without that, it is reminded) and the check after
simulating (`check_garment`) show as cards. **Back to before this message**, under each of your
messages, puts the project back as it was when you sent it (Undo brings the work back) and tells
the model so with your next message. With pieces selected, the message box shows **This piece:
…**: the message is about them, and × takes them off until the selection changes. While it works,
the step in progress shows its time (a simulation, how far it got of its seconds), and what you
write then waits above the box and goes when the turn ends (× takes it back to change it).
**Stop** ends the turn after the current step. Paste a picture or files with Cmd+V (Ctrl+V on Windows and
Linux) while the Assistant is open, wherever the focus is.

**A new chat** says what the project holds and offers requests that fit it (a garment to go with
the one there, a check of seams, strain and pressure, sizes, one from a photo, which first asks
for the picture); a click sends it. Under them, **Remembered for this project** lists the notes
kept in the project file (`assistant_notes`): the person edits them there or in Settings › Own
instructions, the model with `project_notes`, and they go at the start of every conversation.

**Settings.** The settings icon in the Assistant's header opens its own window:

- **Connection**: who answers, whether it is ready, and the model. With providers that suggest
  models (Claude), **Automatic** picks a small model for simple steps (a colour, a fabric,
  simulating again) and a larger one for new garments, fixes, files and a conversation's first
  request (`large_task` in `src/assistant.rs`); **Always the same** uses one. The header's model
  menu has Automatic too, and shows the model the last message went to.
- **Own instructions**: text that goes at the start of every conversation, in every project.
- **Permissions**: see below.
- **Limits and usage**: the plan's limit or the context, this conversation's tokens and money, the
  review pause, pictures (**Only when needed**, or **After each simulation**) and, with an API
  key, a spend cap per conversation: past it, the turn stops after its step and new messages wait
  for a new chat or a higher cap.

**Defaults** puts permissions, the pause, pictures, the cap and Automatic back as they come; the
connection and your instructions stay.

**Asking first.** What the Assistant does inside the project is undone with Undo; what leaves it
is not. So by default it asks before saving the project and before exporting or writing files
(`save_project`, `export_garment`, `render`): a card in the chat shows the file and **Allow**,
**Always in this project** (until FashionCraft closes) and **No**; the window's dot and the
toolbar's turn amber while it waits. Writing something else instead says no and stops the turn
after that step; the message goes then. **Settings › Permissions** sets each kind of step
(editing, simulating and pictures, opening attachments, saving, exporting) to **Without asking**,
**Ask first** or **Never**; looking (summaries, measures, the plan) never asks. A tool that
changes the project counts as editing even when it stands for a window: `measure_fabric` (it
gives pieces the fitted fabric) and `points_of_measure` (unless it only lists). `save_project`
saves a copy (see [below](#the-tools)); with `overwrite` the card says it replaces a file.

**Refused and cut-off answers.** An answer Claude refuses (`stop_reason: refusal`) is not
kept in the conversation, whatever it held: a `tool_use` in it would never get its result, and
Claude rejects every later request with one left unanswered. The chat says it was declined and
the person's next message joins their last turn. An answer cut off by its token limit
(`max_tokens`, or `finish_reason: length` from an OpenAI-compatible API) while it was asking
for tools is neither run nor kept, since its arguments may be cut short: the same request goes
again once, and if that is cut off too the turn ends and says so. An OpenAI-compatible answer
with no words and no tool calls is not kept as it came (`content: null` is refused by servers):
a `refusal` goes back as the model's words and shows as declined; an empty answer shows as such
and is left out.

**When the connection fails.** A request that fails for a moment (the network, a busy service,
or a CLI error that says it can be retried, as Antigravity's `"retryable": true`) is sent again
twice, after 3 and 10 seconds, and the chat says so. If it still fails, the turn ends with what
went wrong in plain words (no JSON) and the work so far stays: write "continue" to go on. A wrong
key, a model name or a used-up limit is not sent again.

**A garment from a photo or sketch.** The Assistant describes the visible silhouette, seams,
neckline, length, fit and fabric, then uses `garment_spec` as its first drafting tool. It uses the
kind and cut options in the tool's schema, including bodysuits, leotards and declarative
`style_cuts` where supported. After the tool drafts, sews and simulates the garment, the Assistant
inspects it with one `screenshot` from the reference angle. It makes at most one spec rebuild or
two or three small seam or length adjustments, then simulates after the adjustments. The Assistant
reports which custom cuts or details still need manual editing on the 2D board. See
[`garment_spec`](garment-spec.md) and `guide('dress_recipes')`.

**How long a job runs.** The Assistant works until the job is done: there is no limit on its
steps. Every 15 steps without a simulation the model is told to simulate the current garment,
read the check and show the result. A successful `garment_spec` call also resets that count. In a
turn with an attached image, or after a `garment_spec` call in the same turn, every six successful
low-level point edits prompt the model to stop sculpting, simulate, take one screenshot and report
which details the person can finish on the 2D board. Every 30
steps or 15 minutes of the model's time the chat shows a card with what the job has taken (and
whether anything is on the body yet), with **Ask for the simpler way** (it stops after the current
step and then asks to start from the drafted garment, simulate it and add the details after) and
**Let it go on**. Two safety stops end a runaway loop, and the chat says which one: the same tool call failing
5 times in a row, or 400 rounds of tools in one turn. To look at the work as it goes, turn on
**Settings › Limits and usage › Review › Pause every N steps** (off by default): it stops after that many steps; the
card says so, **Continue** goes on with everything so far and **Back to before the pause** puts the
project back as it was before those steps.

**Usage.** Beside the provider's name the panel shows what this conversation has used, kept in
memory only: new input, output and cached input tokens (12.4k in · 3.1k out · 40k cached), the
money for API keys (≈, from published prices in `PRICES` in `src/assistant.rs`, which lists
Claude's models; other models show tokens without money until their prices are added) and a small
ring. The ring shows the plan's usage limit where the provider reports it, and otherwise how full
the model's context window is (its tooltip says which):

| Provider | Tokens | Money | Ring |
|---|---|---|---|
| Claude, API key | Each response's `usage` | Price table | Context window |
| ChatGPT / Gemini / local, API | Each response's `usage` | Price table (where listed) | Context window (where listed) |
| Claude Code CLI | `usage` in its `result` | Its `total_cost_usd` (API-equivalent; a subscription is not billed per token) | None reported |
| Codex CLI | `usage` in `turn.completed` | None | The plan limit, when an event carries `rate_limits` (`used_percent`, `window_minutes`) |
| Gemini CLI | `stats.models.*.tokens` | None | None reported |
| Antigravity CLI | What it prints, if any | None | Its `used_percent`, if it prints one |

**Long sessions.** Each request declares a short list of common tools; `more_tools` lists the
others and gives their inputs, and `use_tool` runs one (MCP clients see every tool). After the
first `scene_summary`, the next ones give only what changed, and each later message of the
person's ends with a note from FashionCraft: the scene is as the model last saw it, or what
changed since (by hand, say), so the model need not look again. Every turn remembers the earlier
ones:

- **Claude (API key)** gets the conversation unchanged, only ever added to: Claude's thinking is
  bound to everything before it, so an edited history would be refused or lose it, and the
  unchanged start is what the prompt cache serves.
- **ChatGPT, Gemini, local models and the four CLIs** get the person's messages and attachments
  whole and the recent messages whole; before them, tool results are cut short and screenshots
  become a line of text, in steps of ten messages so that part stays the same from one request
  to the next and the provider's prompt cache serves it. Past about 80 messages, the oldest tool
  steps are left out (said so), but what was said stays: every message of the person's and every
  reply, so a long first job is still known in the next turn.

On a replayed 33-step dress job this took the input from about 751k to 427k tokens (the last
request from 36k to 18k). When a CLI fails, the chat shows the error it gave.

**Small requests.** The system prompt carries a short map of the app (the drafted bases' pieces
and segments, and which tool does each common request), checked against the real drafts by a
test, so a request needs no looking up first. A small change ("make the shirt red") is one tool
call and a one-line reply:
no screenshot, simulation or check unless the drape changes. A message of up to 80 characters
with nothing attached asks the CLIs for low reasoning effort for its first 3 steps, then their
usual effort if the job turns out bigger: Codex `-c model_reasoning_effort="low"`, Claude Code and
Antigravity `--effort low` (Gemini CLI has no such option). Starting a CLI takes 0.02 s (Codex,
Claude Code) to 1.1 s (Gemini), so the time a step takes is the model's.

**Copying and logs.** All text in the chat can be selected and copied, and the copy icon at the
top copies the whole conversation. Each conversation is also written, as it happens, to
`assistant-logs/conversation-<time>.jsonl` in FashionCraft's session folder (on macOS
`~/Library/Application Support/FashionCraft/session/`, on Linux
`~/.local/share/fashioncraft/session/`): the messages, every tool call with its arguments and
result, how long each answer took (`model_seconds`), usage and failures, each line with its time
(`at`) and without picture bytes, so a run can be looked at afterwards. Each message of the
person's names the connection (`provider`: `anthropic`, `codex-cli`…) and the model asked for
(`model`, empty for the provider's or the CLI's default); each answer's `model_seconds` line
names the `provider` and the `model` that answered, as the answer names it (the APIs, Claude
Code and Gemini CLI do; Codex's events do not), else the one asked for, else `null` (a CLI's
default it did not name).

**Rules the Assistant keeps.** It never changes the avatar's pose or body unless asked; with a
draped garment, a pose moves the avatar into place gradually and the cloth follows. Every change
is checked: one that would make cloth start inside other cloth or the body is undone, and while
such a state stands, tools that build on the garment wait until it is cleared. Pieces a cut, a
copy or a merge makes get names of their own and free space on the board, and the Assistant
names pieces for what they are.

Some requests to try:

- "Draft a denim skirt for this avatar, simulate it and show me how it falls."
- "Make a shirt with set-in sleeves, then add a 15 × 17 cm pocket to the front."
- "Add a 2 cm dart at the middle of the front hem and check that every seam closes."
- "Set up sizes S, M, L and XL with M as the base and show me the size chart."
- "Save this as summer-tee and export it as GLB."

**Attaching files.** Press **Attach**, drop files on the Assistant, or press Cmd+V (Ctrl+V on
Windows and Linux) while the Assistant is open, wherever the focus is, with a picture or files on
the clipboard; text still pastes as text into the field that has the focus. On Linux under
Wayland FashionCraft reads the clipboard with `wl-paste` (the wl-clipboard package) when it is
installed, else through XWayland; under X11 with its own reader, then `xclip` when it is
installed. If the clipboard cannot be read, the reason shows under the attachments. Each file shows as a chip above the message; hover it to see what was
read, × takes it off. Files sent without words go with "Look at the attached files." in the
language of the person's earlier messages in that chat (the window's language for a first
message), and the model is told to answer in that language. What the model receives:

| File | The model gets |
|---|---|
| Picture (PNG, JPEG, BMP, TGA, HDR) | The picture, as PNG, at most 1568 px a side. Claude, ChatGPT, Gemini and the four CLIs see it; a local model is told it was attached but cannot see it, and says so. Pictures up to 268 megapixels (about 16384 × 16384 px) and 32 MB are read: a non-interlaced PNG larger than 1568 px a row at a time, averaged down as it goes (a few MB of memory); the others whole (a 15337 × 13803 px progressive JPEG took 1.3 GB and 2.4 s in a debug build). A larger one is refused with its size and a size to export it at; one that cannot be read says which format its bytes are and the decoder's error. |
| PDF | Claude (API key) reads it whole. Other connections are told a PDF was attached that they cannot read, and ask for its pages as pictures or its text. |
| Text, Markdown, JSON, CSV/TSV table | Its text, at most 40,000 characters. |
| DXF, DXF-AAMA/ASTM, SVG pattern | FashionCraft reads it: the number of pieces, each one's size and perimeter, and a picture of the pieces with a 10 cm bar. `open_attachment` opens it in FashionCraft's importer, where the person checks the scale and imports it (undoable). |
| 3D model (OBJ, FBX, glTF, USD, Alembic…) | A note on how FashionCraft opens it; `open_attachment` opens the avatar importer. |
| BVH, PC2, MDD, `.fcfabric`, projects | A note on where FashionCraft opens it. |
| Video, audio, Word, Excel, HEIC, WebP | Not read yet: the model is told so and tells the person (attach screenshots, PDF, CSV or PNG instead). |

Attachments go to the provider you chose, like your messages.

With Claude, FashionCraft opts into Anthropic's server-side fallback (`fallbacks: "default"`). If
the model declines a request, Anthropic retries it on its recommended fallback model, and the chat
says so.

## MCP: Claude Desktop, Claude Code, Cursor, ArtCraft

1. In FashionCraft, open **Settings** and turn on **AI agents › Let AI agents use FashionCraft**.
   While it is off, nothing listens.
2. Copy the **MCP client entry** shown under the switch into your client's MCP settings. For
   Claude Desktop, that is `claude_desktop_config.json`. It looks like this:

   ```json
   {"mcpServers": {"FashionCraft": {"command": "/Applications/FashionCraft.app/Contents/MacOS/fashioncraft-cli", "args": ["mcp"]}}}
   ```

   For Claude Code:

   ```sh
   claude mcp add fashioncraft -- /Applications/FashionCraft.app/Contents/MacOS/fashioncraft-cli mcp
   ```

Where `fashioncraft-cli` is:

| Installed from | Path |
|---|---|
| macOS `.dmg` | `/Applications/FashionCraft.app/Contents/MacOS/fashioncraft-cli` |
| Windows `.msi` | `%LOCALAPPDATA%\Programs\FashionCraft\fashioncraft-cli.exe` |
| Windows portable `.zip` | `fashioncraft-cli.exe`, next to `fashioncraft.exe` |
| Linux `.tar.gz` | `bin/fashioncraft-cli`, next to `bin/fashioncraft` |
| Linux AppImage | The AppImage itself, with the arguments `cli mcp` |

`fashioncraft-cli mcp` follows the convention ArtCraft's AI gateway uses to start every Craft app,
`<app>-cli mcp`.

Each tool's `readOnlyHint` is true only when it changes nothing at all: not for the tools that
edit the project, nor for those that write a file (`save_project`, `export_garment`, `render`),
the project's notes (`project_notes`) or the window's saved settings (`render_settings`,
`camera`'s field of view) (`WRITING_TOOLS` and `Tool::read_only` in `src/agent.rs`).

**How it connects.** `fashioncraft-cli mcp` speaks MCP over stdin and stdout. It forwards each
tool call to the open FashionCraft window over a loopback connection on `127.0.0.1`. Each call
carries a random token that the window writes to `agent-connection.json` in its session folder,
and only your user can read that file. When the window closes or the switch goes off, the file
goes away.

**Limits.**

- The tools need the FashionCraft window open, unless the CLI runs headless (below).
- Pictures of the 3D view (`screenshot`, `camera` with `screenshot`, `check_garment` with a
  view) are drawn for the purpose, so they work while the window is covered or minimised, and
  without the marks drawn over the view. Each costs time and about 1-2k tokens, so the prompt
  asks for one only to verify a finished job, to compare with the person's picture, to place a
  problem the numbers cannot, or when asked, one view per check; a picture fewer than 3 rounds
  after the one before in the same turn comes with a short note saying so. The bench's colour
  cases (`navy-colour-es`, `red-shirt-en`) fail if the model takes a picture. A screenshot of the whole window needs the window
  shown. The other tools also work while the window is covered or minimised.
- A dialog open in the window blocks the tools. After 15 seconds, the agent gets "FashionCraft is
  busy", and nothing runs later.

**Headless.** `fashioncraft-cli mcp --headless` serves the same tools with no window: the CLI
holds the project (`--project <file.json>`, else an empty one on the mannequin or `--avatar`),
its compiled scene and its undo history in memory and runs every tool on the CPU
(`src/agent_headless.rs`, no egui, eframe or wgpu; it builds with `--no-default-features`). The
answers have the window's shapes, because the tools reuse `agent_ops`, `agent_check`,
`agent_build`, `agent_edit`, `agent_base`, `garment_spec` and `authoring`. What differs:

- `simulate`, and `garment_spec`'s drape, run CPU VBD with OGC contact in the calling thread.
  `seconds` are simulated seconds (the window's are wall-clock seconds), capped by
  `--sim-seconds` (10 by default) and a 10-minute wall-clock cap. Seams open wider than 5 cm
  start with the window's transient seam stiffness ramp (0.25 → 0.60 → 1.00); the rest check
  waits for 1.00 and the scene's compiled garment always keeps 1.00. Answers carry
  `simulated_seconds`, `wall_seconds` and `seam_ramp`. `scene_summary` adds the 9-zone comfort
  once the garment is draped.
- `screenshot`, `check_garment` with `view` and `camera` with `screenshot` come from a software
  rasterizer (`agent_headless/raster.rs`): orthographic, flat-shaded, 640 × 960, no textures.
- `command_list` and `command_run` cover undo, redo, `simulation.reset` and the `view.*` turns.
- `open_attachment` opens a picture given with `--attach` as an image, and only those: like the
  window, it never reads other files on the disk.
- `save_project` and `export_garment` (`obj`, `glb`) write to `--documents` (Documents/FashionCraft
  by default). Avatars from `set_avatar` and `avatar_maker` are made in a temporary folder, their
  shape only (no skin or hair). `set_pose` and `pose_joints` pose at once, not gradually.
- `render`, `render_settings`, `grab`, `style_line`, `trace_on_body`, `place_graphic` and
  `attach_prop_3d` need the window and answer with an error that says so.

## The tools

**Looking**

| Tool | What it does |
|---|---|
| `scene_summary` | Every piece (size, segments with ids, lengths and the side they face, internal lines, placement), every seam (the length of each side, and after a simulation its gap in mm and whether it closed), the fabrics with their physical parameters, the avatar's measurements, pose and arrangement points, the sizes, the current selection, warnings (unequal seams, open seams, missed target lengths, pieces sewn to nothing), and the simulation state. The avatar's arrangement points and the avatar, pose and fabric presets come as counts; `lists: true` names them. |
| `piece_detail` | One piece in full: numbered outline points (cm, x right, y down), each segment's end points, length, curve, target length, seam allowance, notches and seams, its internal lines and placement. |
| `size_chart` | The sizes and every point of measure in every size. |
| `screenshot` | A PNG of the 3D view (drawn for the purpose, whatever the window's state), or of the whole window (shown). |

**Selecting and menu commands**

| Tool | What it does |
|---|---|
| `select` | Selects pieces, a segment or internal line, an outline point or a seam, as a click would. |
| `command_list` | The menu commands an agent can run, with what each acts on and whether it can run now. Commands that wait for the mouse or open a window, a file dialog or a web page are left out unless asked for, and then say which agent tool does the job instead. |
| `command_run` | Runs one menu command, optionally selecting its `target` first. It refuses commands an agent cannot use, and commands whose selection is missing, with a message that says what to do. |

**Pattern**

| Tool | What it does |
|---|---|
| `draft_garment` | A base drafted from the avatar's measurements (or the defaults), with overrides in cm (the necklines drop 6.5 cm in front and 2 cm at the back): `tshirt` (kimono sleeves), `shirt` (front, back and two set-in sleeves wrapped around the arms, each cap half eased into the armhole it faces), `dress` (sleeveless A-line), `skirt`, `trousers`. `mode` `add` (the default) wears it over the garment there, which keeps its pieces and drape: it must be draped first; the new garment keeps its arrangement around the avatar, goes on an outer layer, moves up to 8 cm out where it would start inside or within 3 mm of the other cloth (a piece wrapped round the torso or neck by widening its wrap about the same axis; sleeves wrapped round an arm stay), lays out on the 2D board in a column of its own to the right of the pieces there, and its pieces are named after it ("t-shirt front"), in one undo step. `replace` drafts it instead of everything there. It warns when a piece starts touching the body. Each base is cut from a fitting fabric (a t-shirt in jersey, the others in light woven cotton), its own even when added over a garment of the same preset, and the reply names it. |
| `garment_spec` | Builds a whole garment from a description. The model reads the visible or requested features and fills the [spec](garment-spec.md). FashionCraft drafts every piece from the avatar's measurements, sews and places them, then simulates until the cloth comes to rest or 30 s elapse. It reports what it `built`, the seams and the check, as `simulate` does. `mode` works as in `draft_garment`. After inspecting the result, the model makes at most one spec rebuild or two or three small seam or length adjustments. |
| `create_piece` | A new piece from a rectangle or an outline of points, named. |
| `move_points` | Moves outline points by an offset in cm. With `pieces` instead of `piece` it moves the same points of several pieces in one step (a front and a back), so the seams between them stay equal: moving one side of a sewn segment alone is refused, and the error says to do this. |
| `set_segment_length` | Makes a straight segment a given length, keeping its start, end or middle. |
| `add_point` | Splits an unsewn segment. |
| `add_dart` | An edge dart cut and sewn into a straight unsewn segment, or a diamond dart inside the piece. |
| `add_pleats` | Knife, box or inverted box pleats along a segment, tacked or not. |
| `piece_edit` | Renames, duplicates, mirrors (a linked copy), deletes a piece, sets its grain or a segment's seam allowance. |
| `sew` | Sews segments 1:1 or M:N, whole or a stretch, with or without ease. Unless told, it sews the way that does not twist the seam, judged from where the pieces are placed. Pass `stack: true` to add another layer to an already-sewn stretch (`false` by default). |
| `seam_edit` | Removes a seam, or allows or forbids ease on it. |
| `place_piece` | Places a piece on an arrangement point of the avatar (wrapped or flat, at a clearance), after checking it starts clear of the body. |
| `open_attachment` | Opens a pattern or 3D model the person attached in FashionCraft's importer, for the person to check and confirm. |

**Fabric, avatar, sizes**

| Tool | What it does |
|---|---|
| `set_fabric` | Applies a fabric preset (cotton, jersey, wool, denim, leather, silk, linen, nylon, stretch). |
| `set_fabric_parameters` | Weight, thickness, stretch along warp and weft, shear, bending and friction of one fabric. |
| `set_color` | Colours fabrics. |
| `set_avatar` | A body from the avatar library, or the current one reshaped to new measurements. The drape is reset; this is not on the Undo history, as in the menus. |
| `set_pose` | A pose preset: Rest, Arms down, T-pose, Relaxed, Step. |
| `grading` | Creates sizes, adds a size, grows an outline point by an equal step per size, shows a size in 3D. |

**Result**

| Tool | What it does |
|---|---|
| `simulate` | Runs the simulation until the cloth comes to rest (its points slower than 1 cm/s on average and 5 cm/s at most, as `check_garment` judges it; not before 3 s), at most `seconds` (30 by default), then reports the open seams, the warnings and `check_garment`'s short check, so no separate check is needed. `until_settled: false` runs exactly `seconds`. |
| `render` | A photoreal path-traced picture of the 3D view, saved to `Documents/FashionCraft/<name>.png`. Uses the GPU. |
| `save_project` | Saves a copy of the project to `Documents/FashionCraft/<name>.json`. The open project stays tied to its own file, its unsaved mark and its recovery snapshot, so the person's Save still goes where it went. A file already there is replaced only with `overwrite: true`. |
| `export_garment` | Exports the garment to `Documents/FashionCraft/<name>.obj` or `.glb`. |

**Any edit, by name**

| Tool | What it does |
|---|---|
| `edit_ops` | FashionCraft's own edit commands (over 100: every undoable change to a pattern) with their fields as JSON Schema, filtered by words or asked for by name. |
| `edit` | Runs one of them with its fields. It is the raw editing layer (metres), checked by the same code as the menus before it is applied, and undoable. |

The schemas come from the Rust source of `authoring::Command` and the types its fields use, so a
new command or field shows up by itself; a test builds a value from every schema and checks that
the command accepts it. Four commands are not offered, each with its reason (`edit_ops` lists them).

**Mouse tools in centimetres, and exact engines**

| Tool | What it does |
|---|---|
| `transform_piece` | Moves or turns pieces on the 2D board, or in 3D about their centre (world cm: x to the avatar's left, y up, z to its front). |
| `bend_segment` | Curves a segment so its middle moves a given number of cm outward or inward. |
| `style_line` | The 3D view's style-line tool: bends, moves or stretches a segment by a 3D move in cm, across the seams it is sewn into. |
| `add_internal_line` | An internal line through points in cm. |
| `add_buttons` | Buttons or buttonholes, a number of them a given spacing apart. |
| `add_trim` | A zipper, piping (cord), topstitching or a frayed edge on a piece, in one undo step: along a segment, set slightly inside its edge (`offset_cm`; `count` and `spacing_cm` lay parallel runs, such as three sport stripes of piping down a sleeve), or along `path_cm` inside the piece. Sizes in cm by kind: `width_cm` (zipper tape), `diameter_cm` (piping), `rows` and `row_spacing_cm` (topstitch), `length_cm` and `density_per_m` (fray). Every trim is validated before it is applied. Trims are drawn on the cloth's front face: they change the look, not the drape. |
| `place_graphic` | A flat print, patch or badge on a piece, in one undo step: `at_cm` or an `anchor` (centre, upper_left … lower_right, as the piece is drawn on the board), `width_cm` (the height keeps the picture's proportions unless `height_cm` is given), `rotation_degrees`, `side` (front or back of the cloth) and `opacity`. The picture is an attached image, a `.png` or `.jpg` in Documents/FashionCraft, or `swatch_rgb` for a flat colour rectangle or circle made for it. It follows the drape and is cut off at the piece's edge. |
| `attach_prop_3d` | A rigid 3D object fixed on a piece so it follows the cloth, in one undo step: a built-in `primitive` (`box`, `screen_bezel` with a recessed screen, `speaker_cone` or `disc` with a recessed cone, `stud`, `dome`; sizes in cm) or an attached or Documents/FashionCraft 3D file (OBJ, glTF/GLB, STL, PLY, FBX, USD), placed by `at_cm` or `anchor`, turned with `turn_degrees` and scaled. Props are at most 2 m across. They are drawn, not simulated as colliders. |
| `set_sleeve` | Sets a sleeve into its armhole as draft_garment's shirt does: the cap sewn to the front and back armholes with ease (a puffed sleeve is gathered), the underarm closed, and the sleeve wrapped round the avatar's arm below the shoulder, clear of the body. Agents never place a sleeve by moving it. On the stock mannequin the armholes close to under 8 mm (`tests/set_sleeve.rs`). |
| `add_detail` | A patch pocket, a band collar, a placket or a ruffle from a few numbers (a ruffle: a hem's segments, its depth and fullness, 1.6 times the hem by default; it is gathered on and hangs below the hem, with no placing): cut, sewn and laid on the garment, in one undo step. Add details before simulating: a piece that gets a new stitching line is laid out again, so on a draped garment the detail is refused and nothing changes. A band collar's segments may come in any order; they are followed around the neck through the corners the seams join. |
| `pin` | Pins cloth around a point of a piece, removes or moves pins. |
| `grab` | Pulls the cloth at a point by a 3D offset while simulating, then lets go. |
| `trace_on_body` | The 3D pen: a closed line through points on the body becomes a piece laid there. |

**Windows as tools**

| Tool | Window |
|---|---|
| `simulation_settings` | Simulation properties: quality, GPU, iterations, damping, friction, collision distance, gravity, wind, floor, particle distance. |
| `camera` | Camera properties and the View menu; with `screenshot` it returns a picture of the view. |
| `render_settings` | The photoreal render's settings and the 3D view's style. |
| `avatar_maker` | Create avatar (MakeHuman · Anny): settings (0–1, not centimetres), local measures and look; `height_cm` finds the height setting for a height in cm, and every answer gives the body's `height_cm`. |
| `pose_joints` | The pose editor's joints, in degrees. |
| `measure_fabric` | Measure fabric: fits a fabric's parameters to tests on the real cloth and gives it to pieces (every piece when none is named). A slide angle also sets the simulation's friction, which Undo does not restore: the reply says so and how to put it back. |
| `points_of_measure` | Points of measure of the size chart: lists, adds, removes or sets a tolerance. |
| `measure` | The tape tools: body and garment girth at a height and the ease between them, or the distance between two outline points. |

**Checking and knowing**

| Tool | What it does |
|---|---|
| `check_garment` | After simulating: a short list of problems, each with where it is (piece, area, nearest segment, height): open seams with their gaps, strained cloth, tight spots pressing on the body, cloth inside the body, a bust left bare over a low top edge (the cloth should reach 5 cm or more over the bust points), a bodice's side seam standing off the body in a fin, and a drape that has not settled; with `view`, a picture from that view. simulate already returns its short check; call it for every number (`details: true`) or a picture. It answers ok, the problems and the counts; `details: true` adds every number. A sleeve cap eased into its armhole on purpose is not a problem. |
| `guide` | Short notes on pattern making and sewing (grain, ease, seam allowance, notches, darts, set-in sleeves…) and how FashionCraft does each. |
| `project_notes` | Adds or removes one of the notes kept with the project (who it is for, sizes, fabrics, the workshop's rules); they go to the model at the start of every conversation and show in the Assistant's new chat. |

`fashioncraft-cli tools` prints the tools with their input schemas.

**Strain by fabric.** `check_garment` compares each piece's stretch beyond rest length with a
diagnostic threshold for its assigned fabric. Wovens and legacy `woven-reference` use 8 %.
When both material directions extend at least 12 % under 5 N on a 5 cm strip, the threshold is
45 % of the larger extension, rounded to a whole percent and clamped to 8–25 %. The jersey and
stretch presets use 16 % and 25 %, respectively. A spot becomes a problem if at least 1 % of the
piece exceeds its threshold or its peak reaches twice that threshold. With `details: true`, each
strain spot includes `limit_percent`. The report's `strain_limit_percent` gives the 8 % fallback.

**Body comfort zones.** When an avatar is present and the garment has been simulated,
`check_garment` evaluates the 9-zone OGC contact pressure field (`src/body_comfort.rs`:
`NeckClavicle`, `Axilla`, `GroinInseam` at 1.0 kPa; `BustChest` at 1.5 kPa; `Waistline` at 2.0 kPa;
`IliacHip` and `Other` at 2.5 kPa; `UpperThigh` at 3.0 kPa; `Glute` at 3.5 kPa, with semantic
feature attribution). Hotspots reaching `1.05×` their zone limit (`SHOW_RATIO`) are reported in
`problems` and structured metrics are returned in `comfort`.

**Cloth that starts inside cloth.** `add_detail` lays `band_collar` on a collider-aware neck
elliptical frustum and `patch_pocket` by 2D host-triangle projection with outward normal clearance
(`src/garment/sdf_arrange.rs`). When a 2D edit (`move_points`), `place_piece` or `simulation.reset`
creates an OGC initial intersection, `separate_for_ogc` separates only the 3D starting positions of
the edited piece and its directly sewn child bands/cuffs (leaving 2D rest coordinates untouched).
When `simulate` starts with open seams wider than 5 cm, it gently ramps the existing implicit seam
stiffness (`0.25 -> 0.60 -> 1.00`) and always restores `1.00` before the rest check. Any change
that still leaves cloth starting inside other cloth or the body is undone and refused, with the
pieces named. If the simulation pauses on such an intersection, `simulate` and `check_garment` say
so first, name the pieces and where, and tell the agent to undo, move the piece clear or reset the
arrangement.

**Every menu command is covered.** Each command in the registry either runs with `command_run`,
is done by an agent tool (`agent_instead` in `src/atelier/commands.rs`), or has a written reason
why agents cannot do it (`agent_reason`), which `command_list` and `command_run` pass on. A test
(`tests/command_registry.rs`) fails when a command has none, and `agent_use` has no catch-all, so
a new command must be classified before it builds. Currently **229 commands** are registered;
commands with reasons cover file dialogs (agents read and write only `Documents/FashionCraft`), the
person's own settings, image graphics, UV islands by hand, and animation.

**What agents cannot do yet, and why.** Drawing freehand, file dialogs (import, open, export
formats other than OBJ and GLB), placing image graphics, arranging UV islands by hand and
animation. Agents are told so and point the person to the menu. The drafted bases are simplified
blocks: straight armholes and sleeve caps; collars, plackets and pockets come from `add_detail`.
The fabric presets are indicative starting points, not laboratory measurements: calibrate them on
the real fabric (`measure_fabric`) before manufacturing.

## For developers

| File | Role |
|---|---|
| `src/agent.rs` | The tools, the connection file and the MCP server |
| `src/agent_ops.rs` | What the tools read from a garment and the authoring commands their edits become, testable without a window |
| `src/agent_base.rs` | The base tools' descriptions, and the form tools' logic that needs no window |
| `src/agent_edit.rs` | The generic edit: `authoring::Command` from JSON, schemas derived from its source |
| `src/agent_build.rs` | Exact engines: details, bends, buttons, lines, moves, and laying new pieces on the drape |
| `src/garment/sdf_arrange.rs` | Pure-CPU collider-aware collar frustums, host-projected overlays, OGC separation and implicit seam ramp helpers |
| `src/agent_check.rs` | `check_garment`'s signals, 9-zone `BodyComfort` unification and problems |
| `src/agent_guide.rs` | `guide`'s topics |
| `src/agent_eval.rs` | The evaluation's checks and report |
| `src/agent_headless.rs` | `HeadlessSession`: the tools without a window, on the CPU, and its software rasterizer (`agent_headless/raster.rs`) |
| `src/photo_bench.rs` | The photo bench: cases, what the model is sent, the per-field scorer and its three runners |
| `evals/photo-bench/` | Twelve garment pictures with their expected `garment_spec` fields |
| `src/attachments.rs` | Reads attached files into what a model takes |
| `evals/assistant/cases.json` | The evaluation's requests, in Spanish and English |
| `src/bin/fashioncraft-cli.rs` | `fashioncraft-cli` |
| `src/assistant.rs` | The Assistant's protocol for Claude and OpenAI-compatible APIs, and its tool loop |
| `src/atelier/agent_hub.rs` | The window's queue for tool calls and the loopback server |
| `src/atelier/agent_tools.rs` | The tools, run in the window |
| `src/atelier/agent_base_tools.rs` | The base tools, run in the window |
| `src/atelier/assistant_ui.rs` | The Assistant window and its HTTPS transport |
| `src/atelier/assistant_keys.rs` | API key storage |
| `src/atelier/assistant_eval.rs` | Runs the evaluation in the window |
| `src/atelier/commands.rs` | `agent_use`, `agent_target`, `agent_instead`: what each menu command needs from an agent |

`tests/agent.rs` and the tests in `src/assistant.rs` run without a network. They feed canned
answers to the tool loop and to the MCP server. The tests in `src/agent_ops.rs` apply every
editing tool to a drafted garment through `authoring::apply` and check the result; the ones in
`src/agent_eval.rs` check the scorer and that every case names real tools.

### Evaluating the Assistant

`evals/assistant/cases.json` holds typical requests, about half in Spanish, each with checks: the
tools a good answer calls (with which arguments), what the garment's summary shows afterwards or
how it changed, the reply's language and words, and limits on failed calls. A FashionCraft window
runs them against the model chosen in Settings › Assistant:

```sh
HOME=/tmp/fc-eval FASHIONCRAFT_ASSISTANT_EVAL=evals/assistant/cases.json \
  FASHIONCRAFT_ASSISTANT_EVAL_OUT=/tmp/fc-eval/report ./target/release/fashioncraft
```

Each case starts from its garment drafted on the avatar the window opened with, sends its request
as if typed in the Assistant, waits for the turn to end and scores it. `report.md` lists every case
and every failed check, `report.json` keeps the transcripts. `FASHIONCRAFT_ASSISTANT_EVAL_ONLY=dress,seam`
runs only the cases whose ids contain those words. A run spends the provider's usage (about 20
conversations), so run it in a copy with its own `HOME`, never in a window with unsaved work.

Cases may carry `attachments`, files sent with the prompt as a person attaches them, relative to
the cases file and inside its folder (no `..`, root or drive: `agent_eval::contained_path`); old
case files without the field read as before.

### The photo bench

`fashioncraft-cli photo-bench` scores how a model reads `garment_spec` off the pictures in
`evals/photo-bench` (twelve cases), per field: `--verify-cases` builds each case's expected
values headless and must score 100 %; `--transcripts <dir>` scores saved runs; `--provider <id>`
(or `FASHIONCRAFT_ASSISTANT_EVAL` in the environment) runs a model live with the picture attached
and the tools in a headless session. The model gets the picture and the request only. See
`evals/photo-bench/README.md` for the scoring rules and `tests/headless_cli_and_photo_bench.rs`
for their tests.

To see the Assistant at work without an API key, run `scripts/assistant-stand-in.py`, a local
stand-in for both APIs; its header says how.
