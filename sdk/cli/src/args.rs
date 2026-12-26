//! The command line (decision 0008 rules 3–6): every command, its flags and its help. Help lists
//! the commands under "Read-only" and "Changes something", so a person sees at a glance which
//! commands change things.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// What every exit code means (decision 0008 rule 6), shown at the end of the help.
pub const EXIT_CODES: &str = "\
Exit codes:
  0  success
  1  failed for another reason (timeout, internal error, a file that couldn't be written)
  2  the request is wrong (bad arguments or --input, not a project, unknown operation)
  3  the daemon isn't running or can't be reached
  4  the outcome needs a readback (partially applied, or a change is unknown)
  5  refused (permission denied, or approval required)
  6  conflict (stale revision)
  7  Studio, or something else it needs, isn't available (not connected, no usable
     knowledge snapshot for a lookup, or another capability is missing)
  8  doctor found something not ready
  9  the tests ran and at least one failed, or none ran (op run studio.run_tests)
`daemon run` exits like betterstudio-daemon instead: 0 stopped, 1 couldn't start,
3 already running.

With --json, every command prints exactly one JSON value on stdout.";

/// The top-level help: the command list grouped by what each command can change (decision 0008
/// rule 3), then the options and the exit codes. A test checks that every command appears in
/// exactly one group.
pub const TOP_TEMPLATE: &str = "\
{about-with-newline}
{usage-heading} {usage}

Read-only commands (they change nothing and never start the daemon):
  doctor                 Check what's ready, what isn't and what to do next
  sync status            Show the project's script sync and what the daemon tracks
  evidence list          List the saved evidence of changes, newest first
  evidence inspect       Show one evidence record and look again at whether it still holds
  knowledge lookup <name>  Look up a Roblox API by its exact name: its signature, security,
                         what it inherits and its source
  knowledge search <question>  Find what the accepted Roblox docs, and what BetterStudio
                         measured in Studio, say about a plain question
  knowledge read <page>  Read a page that a search found
  knowledge check <file>  Find made-up, misplaced and outdated Roblox names in a script,
                         without running it
  knowledge status       Show this computer's knowledge snapshot and check it for damage
  knowledge changes      Show what the knowledge update that waits would change
  knowledge leaks        Look for text copied from the snapshot before you commit or publish
  daemon status          Show whether the daemon runs, its version and who is connected
  op list                List every operation the daemon offers
  op describe <name>     Show one operation and its input and output schemas
  op run <name>          Run an operation in a read-only session
  tool list              List the tools: operations that inspect meshes, rigs and scenes
  tool describe <name>   Show one tool: what it takes, returns, needs, changes and its limits
  tool run <name>        Run a tool; a very big answer is saved in .betterstudio/answers/
  skills list            List the project's skills and the ones it could install
  skills inspect <id>    Show one skill: what it needs, may run and draws on
  skills use <id>        Start using a skill for a job: prints what to do
  skills read <use> <path>  Print another part of a skill in use
  skills run <use> <tool>  Run a tool that only reads, for a skill in use
  skills report <use>    Show what each page and tool of a use cost in tokens
  skills index           Show the list of the project's skills for its AGENTS.md, for agents
                         without BetterStudio's MCP server
  skills check <folder>  Check a skill package you are writing

Commands that change something:
  connect                Set up a game folder (only with --init or your yes), start the
                         daemon if needed and choose which Studio BetterStudio talks to
  daemon start           Start the daemon in the background
  daemon stop            Stop the daemon, ending every session
  daemon run             Run the daemon in the foreground
  asset approve-upload <file>  Say yes to uploading one model file to Roblox by hand, once
                         (for a person; asks first and uploads nothing itself)
  blender use <program>  Choose the Blender the tools run, on this computer (asks first)
  sync map <dir> <path>  Declare a Script Sync folder in .betterstudio/sync.json (asks
                         first, or --yes)
  skills install <id>    Install a skill that comes with BetterStudio, or with --folder one
                         from a folder (shows what it may do and asks first)
  skills update <id>     Change a skill to its newest version or, as <id>@1.4.0, to that one;
                         with --folder one of your own (asks first)
  skills rollback <id>   Go back to the version from before a skill's last update
  skills remove <id>     Take a skill out of the project
  skills index --write   Put that list in the project's AGENTS.md; later changes to the skills
                         keep it up to date
  knowledge fetch        Download the accepted Roblox docs and build this computer's
                         knowledge snapshot from them; an update waits until you use it
  knowledge use          Use the knowledge update that waits
  knowledge discard      Delete the knowledge update that waits
  knowledge back         Go back to the knowledge from before the last update
  knowledge remove-engine-data  Take Roblox's engine data out of the snapshot and
                         keep it out
  op run --write <name>  Run an operation, letting it change the project or Studio
  tool run --write <name>  The same for a tool, such as asset.import
  skills run-change <use> <tool>  The same for a tool of a skill in use
  mcp                    Serve the operations to an MCP client (such as Claude Code) over
                         stdin and stdout; starts the daemon if needed

Options:
{options}{after-help}";

/// BetterStudio's command-line front door to the core daemon.
#[derive(Debug, Parser)]
#[command(
    name = "betterstudio",
    version,
    about,
    help_template = TOP_TEMPLATE,
    after_help = EXIT_CODES,
    subcommand_value_name = "COMMAND",
)]
pub struct Cli {
    /// Print exactly one JSON value on stdout and nothing else there.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

/// Every top-level command.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// [read-only] Check what's ready, what isn't and what to do next. Never starts the daemon,
    /// writes no file and adds nothing to Studio's undo history.
    Doctor(ProjectArgs),
    /// [changes something] Set up a game folder and choose which Studio BetterStudio talks to.
    /// Initialises the folder only with --init or your yes, starts the daemon if needed, and
    /// writes .betterstudio/studio.json.
    Connect(ConnectArgs),
    /// Script and instance sync.
    #[command(subcommand)]
    Sync(SyncCommand),
    /// Saved evidence of the changes BetterStudio made.
    #[command(subcommand)]
    Evidence(EvidenceCommand),
    /// This computer's copy of the Roblox docs and other accepted sources (decision 0016).
    #[command(subcommand)]
    Knowledge(KnowledgeCommand),
    /// The BetterStudio daemon.
    #[command(subcommand)]
    Daemon(DaemonCommand),
    /// Models that go to Roblox.
    #[command(subcommand)]
    Asset(AssetCommand),
    /// The Blender that BetterStudio's tools run.
    #[command(subcommand)]
    Blender(BlenderCommand),
    /// Operations the daemon offers.
    #[command(subcommand)]
    Op(OpCommand),
    /// Tools: operations that do production work, such as inspecting a mesh.
    #[command(subcommand)]
    Tool(ToolCommand),
    /// Skill packages.
    #[command(subcommand)]
    Skills(SkillsCommand),
    /// [changes something] Serve BetterStudio's operations to an MCP client over stdin and
    /// stdout, for the client to start as a child process. Starts the daemon if needed and holds
    /// one session, read-write unless --read-only, so its client can change Studio. --json does
    /// nothing here: stdout carries only MCP messages, and logs go to stderr.
    Mcp(McpArgs),
}

/// `mcp`'s flags.
#[derive(Debug, Args)]
pub struct McpArgs {
    #[command(flatten)]
    pub project: ProjectArgs,
    /// Open a read-only session, so nothing the client asks for can change anything.
    #[arg(long)]
    pub read_only: bool,
}

/// `--project`, for commands that work on one project.
#[derive(Debug, Args)]
pub struct ProjectArgs {
    /// The game folder (default: the current folder).
    #[arg(long, value_name = "FOLDER")]
    pub project: Option<PathBuf>,
}

/// The highest access a new project file allows agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum MaxAccess {
    /// Agents may only read.
    ReadOnly,
    /// Agents may also change the project and Studio.
    ReadWrite,
}

/// `connect`'s flags.
#[derive(Debug, Args)]
pub struct ConnectArgs {
    #[command(flatten)]
    pub project: ProjectArgs,
    /// The Studio to talk to, by the id `doctor` or `connect` lists. Without it, connect asks on
    /// a terminal; with --json it stops (exit 2) and lists the Studios.
    #[arg(long, value_name = "ID")]
    pub studio: Option<String>,
    /// Initialise the folder if it isn't a BetterStudio project yet (writes only .betterstudio/).
    /// Needed when connect can't ask, such as with --json.
    #[arg(long)]
    pub init: bool,
    /// With --init: the highest access the new project file allows agents.
    #[arg(long, value_enum, value_name = "LEVEL", default_value = "read_write")]
    pub max_access: MaxAccess,
}

/// `sync` subcommands.
#[derive(Debug, Subcommand)]
pub enum SyncCommand {
    /// [read-only] Show the project's script sync (the sync tool, each mapped script file's
    /// revision and Git state, and the state a check or write last saw) and the Studio
    /// instances the daemon tracks. Never calls Studio and never starts the daemon.
    Status(ProjectArgs),
    /// [changes something] Declare that Script Sync keeps <DIR> in step with the Studio
    /// instance <STUDIO_PATH>, in .betterstudio/sync.json. Asks first on a terminal; --yes
    /// skips the question, and --json or no terminal needs it. Writes only that file and never
    /// starts the daemon.
    Map(MapArgs),
}

/// `evidence` subcommands (decision 0012 rule 14).
#[derive(Debug, Subcommand)]
pub enum EvidenceCommand {
    /// [read-only] List the project's evidence records, newest first, with the ones known to be
    /// stale marked. It never says which records are current: `evidence inspect` looks. Never
    /// starts the daemon and changes nothing.
    List(EvidenceListArgs),
    /// [read-only] Show one evidence record and look at the file and Studio again before saying
    /// whether it is current, stale or unconfirmed. Never starts the daemon and changes nothing
    /// in the project or the place.
    Inspect(EvidenceInspectArgs),
}

/// A record's result, as `evidence list --result` takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum EvidenceResultArg {
    Pass,
    Fail,
    NotRun,
    Blocked,
    Inconclusive,
}

impl EvidenceResultArg {
    /// The word the daemon takes.
    pub fn word(self) -> &'static str {
        match self {
            EvidenceResultArg::Pass => "pass",
            EvidenceResultArg::Fail => "fail",
            EvidenceResultArg::NotRun => "not_run",
            EvidenceResultArg::Blocked => "blocked",
            EvidenceResultArg::Inconclusive => "inconclusive",
        }
    }
}

/// `evidence list`'s arguments.
#[derive(Debug, Args)]
pub struct EvidenceListArgs {
    #[command(flatten)]
    pub project: ProjectArgs,
    /// Only records that tested this file (a path relative to the project folder).
    #[arg(long, value_name = "PATH")]
    pub file: Option<String>,
    /// Only records with this result.
    #[arg(long, value_enum, value_name = "RESULT")]
    pub result: Option<EvidenceResultArg>,
    /// At most this many records, 1 to 200 (default 20).
    #[arg(long, value_name = "N")]
    pub limit: Option<u32>,
}

/// `evidence inspect`'s arguments.
#[derive(Debug, Args)]
pub struct EvidenceInspectArgs {
    #[command(flatten)]
    pub project: ProjectArgs,
    /// The record: an ID from a change's evidence_ids or from `evidence list`.
    #[arg(long, value_name = "ID")]
    pub id: String,
}

/// `knowledge` subcommands (roadmap 2D and 2G). None needs a project or the daemon, and no agent
/// can reach those that change something through BetterStudio: a person runs them in a terminal.
#[derive(Debug, Subcommand)]
pub enum KnowledgeCommand {
    /// [read-only] Look up exact Roblox API names in this computer's snapshot: signature, where
    /// each is, security, inheritance, deprecation and source. A name that isn't in Roblox's
    /// reference is said not to be, and never guessed. Uses no internet. Exits 0 whenever the
    /// reference could be read, and 7 without a usable snapshot.
    Lookup(LookupArgs),
    /// [read-only] Find passages for a plain question in this computer's snapshot and in what
    /// BetterStudio measured in Studio, each with its source, date or Studio build. It compares
    /// words: whether a passage answers the question is for you to judge. Says so when nothing
    /// fits, and exits 0. Uses no internet. Exits 7 without a usable snapshot.
    Search(SearchArgs),
    /// [read-only] Read a page of this computer's snapshot, a part at a time. Exits 7 without a
    /// usable snapshot.
    Read(ReadArgs),
    /// [read-only] Find the uses of Roblox's API in one Luau script that are mistakes or outdated
    /// by this computer's snapshot: names that are made up, on the wrong type, or not for this kind
    /// of script. The script is
    /// never run, and what its text can't settle is called unsure. Uses no internet. Exits 0
    /// whatever it finds, 2 for a file it can't check, and 7 without a usable snapshot.
    Check(CheckArgs),
    /// [read-only] Show this computer's knowledge snapshot: its sources, commits and dates, the
    /// Studio build it is for and what is missing, and which other copies there are: an update
    /// that waits, and the one from before the last update. Reads all of them to check for damage.
    /// Exits 1 when there is none in use or that one is damaged.
    Status,
    /// [read-only] Show what the update that `fetch` got would change: commits, dates and Studio
    /// build, names added, gone, newly deprecated and otherwise changed, pages added, gone and
    /// changed, and which of BetterStudio's listed disagreements need to be read again. Exits 1
    /// when no update waits.
    Changes(ChangesArgs),
    /// [read-only] Look for text copied from the snapshot, which must never reach the public
    /// repository (decision 0016). Exits 1 when it finds any, naming the place but never showing
    /// the text, and when there was something it couldn't check.
    Leaks(LeaksArgs),
    /// [changes something] Download the sources decision 0016 accepts, at the commits in
    /// knowledge/sources.json, and build this computer's snapshot from them. It uses the
    /// internet and stops if a license has changed. When there is a snapshot already and the new
    /// one differs, the new one waits: see `knowledge changes`, then `knowledge use` or
    /// `knowledge discard`. It replaces an update that waited before.
    Fetch(FetchArgs),
    /// [changes something] Use the update that waits, in one step. It is checked again first,
    /// and refused when it is worse by a fixed rule than the snapshot in use, which no option
    /// changes. That one is kept, and `knowledge back` returns to it. An older one is deleted.
    Use,
    /// [changes something] Delete the update that waits. The snapshot in use stays.
    Discard,
    /// [changes something] Go back to the snapshot from before the last update, exactly as it was.
    /// The one in use until now waits then, unless a newer one does.
    Back,
    /// [changes something] Take every engine data field (types, signatures, security and so on;
    /// decision 0016 row 3b) out of this computer's snapshot, and out of the one from before the
    /// last update, and keep them out of later fetches. An update that waits is deleted. When the
    /// snapshot in use or `current.json`, the file that names the copies, is missing or damaged,
    /// every copy is deleted, because each could still have engine data. (One whose name can still
    /// be read may stay, without it.) Otherwise everything else still works.
    RemoveEngineData,
}

/// `knowledge lookup`'s arguments.
#[derive(Debug, Args)]
pub struct LookupArgs {
    /// Exact names, capitals included, at most 20: `Type`, `Type.Member`, `Type:Method`,
    /// `Enum.Name.Item`. `Class.`, `Datatype.`, `Enum.`, `Library.` or `Global.` in front says
    /// which one is meant.
    #[arg(required = true, value_name = "NAME")]
    pub names: Vec<String>,
    /// Show only this part of one name, to read the rest of a long one.
    #[arg(long, value_enum, value_name = "PART")]
    pub read: Option<LookupPart>,
    /// Where in that part to begin.
    #[arg(long, value_name = "N", requires = "read")]
    pub from: Option<u32>,
    /// Which snapshot to go on in, as the answer before this one says. Without it, a person who
    /// switched to another copy meanwhile would mix the two.
    #[arg(long, value_name = "ID", requires = "from")]
    pub snapshot: Option<String>,
}

/// `knowledge search`'s arguments.
#[derive(Debug, Args)]
pub struct SearchArgs {
    /// The question, in English. Say whether it is about the client or the server, editing or a
    /// playtest, a plugin or a game.
    #[arg(required = true, value_name = "QUESTION")]
    pub question: Vec<String>,
    /// Which passage to begin with, to see more of them.
    #[arg(long, value_name = "N")]
    pub from: Option<u32>,
    /// Which snapshot to go on in, as the answer before this one says. Without it, a person who
    /// switched to another copy meanwhile would mix the two.
    #[arg(long, value_name = "ID", requires = "from")]
    pub snapshot: Option<String>,
}

/// `knowledge read`'s arguments.
#[derive(Debug, Args)]
pub struct ReadArgs {
    /// The page's id, as a search shows it.
    #[arg(value_name = "PAGE")]
    pub page: String,
    /// Where to begin, in characters.
    #[arg(long, value_name = "N")]
    pub from: Option<u32>,
    /// Which snapshot to go on in, as the answer before this one says. Without it, a person who
    /// switched to another copy meanwhile would mix the two.
    #[arg(long, value_name = "ID", requires = "from")]
    pub snapshot: Option<String>,
}

/// `knowledge check`'s arguments.
#[derive(Debug, Args)]
pub struct CheckArgs {
    /// The script's file.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,
    /// What kind of script it is. Without this, the file's name tells where it runs, but not whether
    /// it is a plugin's: then what only plugins may use is unsure.
    #[arg(long, value_name = "KIND", value_enum)]
    pub kind: Option<CheckKind>,
    /// Which finding to begin with, to see more of them.
    #[arg(long, value_name = "N")]
    pub from: Option<u32>,
    /// Which snapshot to go on in, as the answer before this one says. Without it, a person who
    /// switched to another copy meanwhile would mix the two.
    #[arg(long, value_name = "ID", requires = "from")]
    pub snapshot: Option<String>,
}

/// The kinds of script, by what they may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CheckKind {
    /// A Script that runs on the server
    Server,
    /// A LocalScript, or a Script that runs on the client
    Client,
    /// A ModuleScript, which runs wherever it is required
    Module,
    /// Any script of a Studio plugin
    Plugin,
}

impl From<CheckKind> for betterstudio_knowledge::check::ScriptKind {
    fn from(kind: CheckKind) -> Self {
        match kind {
            CheckKind::Server => Self::Server,
            CheckKind::Client => Self::Client,
            CheckKind::Module => Self::Module,
            CheckKind::Plugin => Self::Plugin,
        }
    }
}

/// The parts of a lookup that can be long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LookupPart {
    Members,
    Elsewhere,
    Children,
    Text,
}

impl From<LookupPart> for betterstudio_knowledge::lookup::Part {
    fn from(part: LookupPart) -> Self {
        match part {
            LookupPart::Members => Self::Members,
            LookupPart::Elsewhere => Self::Elsewhere,
            LookupPart::Children => Self::Children,
            LookupPart::Text => Self::Text,
        }
    }
}

/// `knowledge changes`' arguments.
#[derive(Debug, Args)]
pub struct ChangesArgs {
    /// Show every name and page, not only how many there are.
    #[arg(long)]
    pub all: bool,
}

/// `knowledge fetch`'s arguments.
#[derive(Debug, Args)]
pub struct FetchArgs {
    /// Bring back the engine data that `knowledge remove-engine-data` took out.
    #[arg(long)]
    pub with_engine_data: bool,
}

/// `knowledge leaks`' arguments.
#[derive(Debug, Args)]
pub struct LeaksArgs {
    /// Files and folders to look through, or `-` for standard input, such as a pull request's
    /// text or a test's output (default: every file Git tracks or would add in the current
    /// repository).
    #[arg(value_name = "PATH")]
    pub paths: Vec<PathBuf>,
    /// Look only through what was added since this commit, such as origin/main: each commit's
    /// message and added lines, what is staged, what isn't yet, and new files.
    #[arg(long, value_name = "COMMIT", conflicts_with = "paths")]
    pub since: Option<String>,
}

/// The sync tools `sync map` can declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum MapTool {
    /// Roblox Studio's built-in Script Sync. A Rojo project needs no `sync map`: its
    /// default.project.json is read as it is.
    ScriptSync,
}

/// `sync map`'s arguments.
#[derive(Debug, Args)]
pub struct MapArgs {
    /// The folder Script Sync writes the instance into, relative to the project folder. Script
    /// Sync creates a folder named after the synced instance inside the folder you pick, so
    /// this is that inner folder, such as scripts/ServerScriptService.
    pub dir: String,
    /// The Studio instance whose children are the folder's contents, as a dot path such as
    /// ServerScriptService or ReplicatedStorage.Shared.
    pub studio_path: String,
    /// The sync tool.
    #[arg(long, value_enum, default_value = "script_sync")]
    pub tool: MapTool,
    /// Write without asking.
    #[arg(long)]
    pub yes: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `daemon` subcommands.
#[derive(Debug, Subcommand)]
pub enum DaemonCommand {
    /// [changes something] Run the daemon in the foreground until Ctrl-C or `daemon stop`.
    /// Exits like betterstudio-daemon: 0 stopped, 1 couldn't start, 3 already running (here 3
    /// doesn't mean "not running").
    Run,
    /// [changes something] Start the daemon in the background if it isn't running, and wait
    /// until it answers (up to 10 seconds, or 30 more while an old daemon is still shutting
    /// down). Exits 0 if it was already running.
    Start,
    /// [changes something] Stop the daemon, ending every session of every project, and wait
    /// until it no longer answers (up to 15 seconds). Exits 3 if it wasn't running.
    Stop,
    /// [read-only] Show whether the daemon is running, its version, sessions and uptime. Never
    /// starts it; exits 3 if it isn't running.
    Status,
}

/// `asset` subcommands.
#[derive(Debug, Subcommand)]
pub enum AssetCommand {
    /// [changes something] Say yes to uploading one version of one .glb file to Roblox, once. It is for
    /// a person only: it shows what is uploaded, asks in a terminal, and has no flag to skip that. (It
    /// can't stop an agent that opens a terminal of its own: docs/upload-by-hand.md.) It uploads
    /// nothing. It keeps the file and your yes in .betterstudio/imports/ in your home folder,
    /// and asset.import_by_hand then gives the steps to import it in Studio yourself. With --take-back, it
    /// ends an earlier yes for the file instead.
    ApproveUpload(ApproveUploadArgs),
}

/// `asset approve-upload`'s arguments.
#[derive(Debug, Args)]
pub struct ApproveUploadArgs {
    /// The .glb file, in the project.
    pub file: String,
    /// Take back the yes you gave this file before, instead of giving one. It never counts again. What
    /// BetterStudio knows of earlier imports is kept. Name the file as it was when you said yes, in the
    /// same project folder. If you pressed Import, let your agent check what arrived first: afterwards
    /// it can't.
    #[arg(long)]
    pub take_back: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `blender` subcommands.
#[derive(Debug, Subcommand)]
pub enum BlenderCommand {
    /// [changes something] Choose the Blender the tools run, on this computer and for every project.
    /// Only a person can: it asks in a terminal, and there is no flag to skip that. It writes
    /// .betterstudio/blender.json in your home folder; delete that file to go back to the newest
    /// Blender in the usual place.
    Use(BlenderUseArgs),
}

/// `blender use`'s arguments.
#[derive(Debug, Args)]
pub struct BlenderUseArgs {
    /// Blender's program, its folder or, on macOS, its app.
    pub program: PathBuf,
}

/// `op` subcommands.
#[derive(Debug, Subcommand)]
pub enum OpCommand {
    /// [read-only] List every operation the daemon offers, grouped by whether it changes
    /// something.
    List,
    /// [read-only] Show one operation: what it does, its side effects, cost, duration, and its
    /// input and output schemas.
    Describe(DescribeArgs),
    /// Run one operation. [read-only] by default: the session is read-only, so an operation that
    /// changes something is refused (exit 5). [changes something] with --write. A daemon.*
    /// operation runs only if it is read-only, even with --write: stop the daemon with
    /// `betterstudio daemon stop`.
    Run(RunArgs),
}

/// `op describe`'s arguments.
#[derive(Debug, Args)]
pub struct DescribeArgs {
    /// The operation's name, such as studio.read.
    pub name: String,
    /// Which version (default: the newest the daemon offers).
    #[arg(long, value_name = "N")]
    pub version: Option<u32>,
}

/// `op run`'s arguments.
#[derive(Debug, Args)]
pub struct RunArgs {
    /// The operation's name, such as studio.read.
    pub name: String,
    /// Which version of its input and output to speak (default: the newest the daemon offers).
    #[arg(long, value_name = "N")]
    pub version: Option<u32>,
    /// The input: a JSON object, `@file` to read one from a file, or `@-` for stdin
    /// (default: {}). A studio_id left out is filled from .betterstudio/studio.json when the
    /// operation requires one, and for sync.check, sync.read_script and sync.write_script.
    #[arg(long, value_name = "JSON|@FILE")]
    pub input: Option<String>,
    /// Plan only: report the changes the operation would make and apply none.
    #[arg(long)]
    pub dry_run: bool,
    /// Stop with a conflict (exit 6) if the current revision isn't this one.
    #[arg(long, value_name = "REVISION")]
    pub expected_revision: Option<String>,
    /// Apply at most once per project; a repeat gets the first result.
    #[arg(long, value_name = "KEY")]
    pub idempotency_key: Option<String>,
    /// Open a read-write session, so the operation may change the project or Studio. Without
    /// it, nothing can change.
    #[arg(long)]
    pub write: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `tool` subcommands (spec §13.3).
#[derive(Debug, Subcommand)]
pub enum ToolCommand {
    /// [read-only] List every tool the daemon offers.
    List,
    /// [read-only] Show one tool: what it does, its version, what it needs and can leave behind,
    /// its time and size limits, and its input and output schemas.
    Describe(DescribeArgs),
    /// Run one tool. [read-only] by default: the session is read-only, so a tool that changes
    /// something, such as asset.import, is refused (exit 5). [changes something] with --write. A
    /// run that isn't finished at its time limit fails with `timeout`, and Ctrl-C ends it with
    /// `cancelled`; either way any program it started is stopped. asset.import is only cancelled
    /// before it adds its model; after that it finishes, and says so. A long run says on stderr
    /// every 5 s that it still runs. An answer over 32 KB is saved in the project's
    /// .betterstudio/answers/, and the result says where.
    Run(ToolRunArgs),
}

/// `tool run`'s arguments.
#[derive(Debug, Args)]
pub struct ToolRunArgs {
    /// The tool's name, such as mesh.inspect.
    pub name: String,
    /// Which version (default: the newest the daemon offers).
    #[arg(long, value_name = "N")]
    pub version: Option<u32>,
    /// The input: a JSON object, a file that holds one (`file` or `@file`), or `@-` for stdin
    /// (default: {}). A studio_id left out is filled from .betterstudio/studio.json when the tool
    /// requires one.
    #[arg(long, value_name = "JSON|FILE")]
    pub input: Option<String>,
    /// Only check the input and its files, and run nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Open a read-write session, so a tool may change the project or Studio. Without it, nothing
    /// can change.
    #[arg(long)]
    pub write: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills` subcommands (decision 0019).
#[derive(Debug, Subcommand)]
pub enum SkillsCommand {
    /// [read-only] List the project's skills, each with its exact version, whether it can be used on
    /// this computer and what to do if not, and the skills that come with BetterStudio and could be
    /// installed. Never starts the daemon.
    List(SkillsListArgs),
    /// [read-only] Show one skill without its pages: its version, status, needs, conflicts, the
    /// tools it may run, its sources and their licenses. It doesn't have to be installed. Never
    /// starts the daemon.
    Inspect(SkillsInspectArgs),
    /// [read-only] Start using one of the project's skills for a job. Prints its entry page, which
    /// says what to do and which parts to read when, and the use's ID. The use keeps this exact
    /// version, whatever the project does meanwhile, until 7 days after its last command. Never
    /// starts the daemon.
    Use(SkillsUseArgs),
    /// [read-only] Print another part of a skill in use. One use may read about 4,000 tokens of entry
    /// pages and workflows and 6,000 of other parts, and each reading counts. Never starts the
    /// daemon.
    Read(SkillsReadArgs),
    /// [read-only] Run a tool that only reads, for a skill in use, and name the skill and its
    /// version with the answer. Only a tool that the skill declares, with all that the tool needs
    /// and can leave behind. Ctrl-C cancels it. Never starts the daemon.
    Run(SkillsRunArgs),
    /// [changes something] Run a tool that changes the project or Studio, such as asset.import, for
    /// a skill in use. Only a tool that the skill declares, with all that it needs and changes, and
    /// never one that leads to an upload or can't be undone. Never starts the daemon.
    RunChange(SkillsRunArgs),
    /// [read-only] Show which pages a use of a skill has read and which tools it called, about how many
    /// tokens each cost and which versions it keeps. Never starts the daemon.
    Report(SkillsReportArgs),
    /// [changes something] Install a skill: records its exact version and checksum in
    /// betterstudio.lock.json, which belongs in Git, and keeps a copy in .betterstudio/skills/. If
    /// the project has the skill already, puts that version's files back. A skill from a folder
    /// shows what it may do and asks first, so only a person can install it, in a terminal; the yes
    /// is for this computer and is kept in the home folder. Never starts the daemon.
    Install(SkillsInstallArgs),
    /// [changes something] Change skills to other versions, all in one step. The version before stays
    /// in betterstudio.lock.json, and `skills rollback` goes back to it. Refused, and nothing
    /// changes, if a version doesn't fit the project's other skills or its own changes in
    /// betterstudio.overrides/. One of your own, from a folder, shows what it may do and asks first,
    /// so only a person can update it, in a terminal. Never starts the daemon.
    Update(SkillsUpdateArgs),
    /// [changes something] Put back the versions from before the last update of these skills, all in
    /// one step, and forget the later ones. Refused, and nothing changes, if a version doesn't fit
    /// or isn't on this computer any more. Never starts the daemon.
    Rollback(SkillsRollbackArgs),
    /// [changes something] Take a skill out of the project's betterstudio.lock.json. Refused while
    /// another skill needs it. Never starts the daemon.
    Remove(SkillsRemoveArgs),
    /// [read-only] Show the list of the project's skills for the AGENTS.md in its main folder, for
    /// agents that don't have BetterStudio's MCP server. [changes something] with --write: puts it
    /// in that file, between two marker lines, and later changes to the skills keep it up to date.
    /// Nothing outside those lines is ever changed. Needs no daemon.
    Index(SkillsIndexArgs),
    /// [read-only] Check the skill package in a folder, as installing would, for whoever writes it.
    /// Exits 2 and names the file and the field if something is wrong. It never prints the
    /// package's own text, installs nothing, runs nothing and needs no daemon.
    Check(SkillsCheckArgs),
}

/// `skills list`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsListArgs {
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills inspect`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsInspectArgs {
    /// The skill's ID, from `skills list`.
    pub id: String,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills use`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsUseArgs {
    /// The skill's ID, from `skills list`.
    pub id: String,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills read`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsReadArgs {
    /// The use's ID, from `skills use`.
    #[arg(value_name = "USE")]
    pub use_id: String,
    /// The part's path, as the skill's pages write it.
    pub path: String,
    /// Read a part of this skill instead, which the used one needs.
    #[arg(long, value_name = "ID")]
    pub skill: Option<String>,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills run`'s and `skills run-change`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsRunArgs {
    /// The use's ID, from `skills use`.
    #[arg(value_name = "USE")]
    pub use_id: String,
    /// The tool's name, as the skill's page gives it.
    pub tool: String,
    /// Run it for this skill instead, which the used one needs and which declares it.
    #[arg(long, value_name = "ID")]
    pub skill: Option<String>,
    /// The tool's input, as for `tool run`.
    #[arg(long, value_name = "JSON|FILE")]
    pub input: Option<String>,
    /// Only check the input, and run or change nothing.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills report`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsReportArgs {
    /// The use's ID, from `skills use`.
    #[arg(value_name = "USE")]
    pub use_id: String,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills install`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsInstallArgs {
    /// The ID of a skill that comes with BetterStudio.
    #[arg(required_unless_present = "folder", conflicts_with = "folder")]
    pub id: Option<String>,
    /// The exact version, such as 1.4.0. Without it, the version the project has, or else the
    /// newest one that is through its checks.
    #[arg(long, conflicts_with = "folder")]
    pub version: Option<String>,
    /// Install the package in this folder instead. Only a person can, in a terminal.
    #[arg(long, value_name = "FOLDER")]
    pub folder: Option<PathBuf>,
    /// Say what would change and change nothing.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills update`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsUpdateArgs {
    /// The IDs of skills that come with BetterStudio, each with a version if it isn't to be the
    /// newest one that is through its checks: `mesh-check@1.4.0`.
    #[arg(
        value_name = "ID[@VERSION]",
        required_unless_present = "folder",
        conflicts_with = "folder"
    )]
    pub skills: Vec<String>,
    /// Update a skill of your own to the package in this folder instead. Only a person can, in a
    /// terminal.
    #[arg(long, value_name = "FOLDER")]
    pub folder: Option<PathBuf>,
    /// Say what would change and change nothing.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills rollback`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsRollbackArgs {
    /// The skills' IDs.
    #[arg(value_name = "ID", required = true)]
    pub ids: Vec<String>,
    /// Say what would change and change nothing.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills remove`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsRemoveArgs {
    /// The skill's ID.
    pub id: String,
    /// Say what would change and change nothing.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills index`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsIndexArgs {
    /// Put the list in the project's AGENTS.md, or bring the one there up to date.
    #[arg(long)]
    pub write: bool,
    #[command(flatten)]
    pub project: ProjectArgs,
}

/// `skills check`'s arguments.
#[derive(Debug, Args)]
pub struct SkillsCheckArgs {
    /// The package's folder: the one with skill.toml in it.
    pub folder: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// Every leaf command, as `group sub` paths.
    fn leaves() -> Vec<(String, String)> {
        fn walk(prefix: &str, command: &clap::Command, out: &mut Vec<(String, String)>) {
            for sub in command.get_subcommands() {
                let path = format!("{prefix}{}", sub.get_name()).trim().to_string();
                if sub.has_subcommands() {
                    walk(&format!("{path} "), sub, out);
                } else {
                    let about = sub.get_about().map(|a| a.to_string()).unwrap_or_default();
                    out.push((path, about));
                }
            }
        }
        let mut out = Vec::new();
        walk("", &Cli::command(), &mut out);
        out
    }

    #[test]
    fn help_lists_every_command_under_read_only_or_changes_something() {
        let (read_only, changes) = TOP_TEMPLATE
            .split_once("Commands that change something:")
            .unwrap();
        let read_only = read_only.split_once("Read-only commands").unwrap().1;
        let changes = changes.split_once("Options:").unwrap().0;
        let listed = |group: &str, path: &str| {
            group
                .lines()
                .filter(|line| {
                    line.strip_prefix("  ")
                        .and_then(|rest| rest.strip_prefix(path))
                        .is_some_and(|rest| rest.starts_with(' '))
                })
                .count()
        };
        let all = leaves();
        assert!(all.len() >= 7, "{all:?}");
        for (path, about) in all {
            let (r, c) = (listed(read_only, &path), listed(changes, &path));
            if ["op run", "tool run", "skills index"].contains(&path.as_str()) {
                // Read-only by default, changing with --write: listed once in each group.
                assert_eq!((r, c), (1, 1), "{path}");
                assert!(about.contains("[read-only]") && about.contains("[changes something]"));
            } else {
                assert_eq!(r + c, 1, "{path} must be in exactly one group");
                let tag = if r == 1 {
                    "[read-only]"
                } else {
                    "[changes something]"
                };
                assert!(
                    about.starts_with(tag),
                    "{path}'s help starts with {tag}: {about}"
                );
            }
        }
    }

    #[test]
    fn the_arguments_are_consistent() {
        Cli::command().debug_assert();
    }
}
