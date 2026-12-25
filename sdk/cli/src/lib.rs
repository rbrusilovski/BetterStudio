//! The `betterstudio` command (decision 0008): BetterStudio's CLI front door to the core
//! daemon, and its MCP server ([`mcp`], `betterstudio mcp`). Code both share with later clients
//! lives in `betterstudio_sdk::frontdoor`; this crate holds the argument parsing, rendering,
//! starting the daemon ([`daemon::ensure_daemon`], [`daemon::ensure_session`]) and `connect`'s
//! `init` through `betterstudio-core`.

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod args;
pub mod asset;
pub mod blender;
pub mod check;
pub mod connect;
pub mod daemon;
pub mod doctor;
pub mod evidence;
pub mod knowledge;
pub mod lookup;
pub mod mcp;
pub mod op;
pub mod output;
pub mod search;
mod skill_text;
pub mod skills;
pub mod sync;

use std::process::ExitCode;

use betterstudio_protocol::{SKILLS_RUN, SKILLS_RUN_CHANGE};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit};
use clap::Parser;
use clap::error::ErrorKind;

use crate::args::{
    AssetCommand, BlenderCommand, Cli, Command, DaemonCommand, EvidenceCommand, KnowledgeCommand,
    OpCommand, SkillsCommand, SyncCommand, ToolCommand,
};
use crate::output::Output;

/// Parses the command line, runs the command and returns its exit code (decision 0008 rule 6).
pub fn main() -> ExitCode {
    // The daemon starts its own program again to read files with.
    if let Some(code) = betterstudio_core::tools::read_if_asked() {
        return code;
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => return usage_error(&err),
    };
    let command = match cli.command {
        // The daemon itself, with betterstudio-daemon's exit codes (0008 rule 2).
        Command::Daemon(DaemonCommand::Run) => return betterstudio_core::daemon::run(),
        // The MCP server, with its own runtime: stdout is the MCP protocol, so `--json` and the
        // human text don't apply (0008 rule 12).
        Command::Mcp(args) => return mcp::main(args),
        command => command,
    };
    let out = Output { json: cli.json };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            let err = FrontDoorError::local(format!("couldn't start the async runtime: {err}"));
            return ExitCode::from(out.fail(&err));
        }
    };
    ExitCode::from(runtime.block_on(run(out, command)))
}

async fn run(out: Output, command: Command) -> u8 {
    match command {
        Command::Doctor(args) => doctor::run(out, args).await,
        Command::Connect(args) => connect::run(out, args).await,
        Command::Sync(SyncCommand::Status(args)) => sync::run(out, args).await,
        Command::Sync(SyncCommand::Map(args)) => sync::map(out, args),
        Command::Evidence(EvidenceCommand::List(args)) => evidence::list(out, args).await,
        Command::Evidence(EvidenceCommand::Inspect(args)) => evidence::inspect(out, args).await,
        Command::Knowledge(KnowledgeCommand::Lookup(args)) => lookup::run(out, args),
        Command::Knowledge(KnowledgeCommand::Search(args)) => search::search(out, args),
        Command::Knowledge(KnowledgeCommand::Read(args)) => search::read(out, args),
        Command::Knowledge(KnowledgeCommand::Check(args)) => check::run(out, &args),
        Command::Knowledge(KnowledgeCommand::Status) => knowledge::status(out),
        Command::Knowledge(KnowledgeCommand::Leaks(args)) => knowledge::leaks(out, &args),
        Command::Knowledge(KnowledgeCommand::Fetch(args)) => knowledge::fetch(out, &args),
        Command::Knowledge(KnowledgeCommand::Changes(args)) => knowledge::changes(out, &args),
        Command::Knowledge(KnowledgeCommand::Use) => knowledge::use_update(out),
        Command::Knowledge(KnowledgeCommand::Discard) => knowledge::discard(out),
        Command::Knowledge(KnowledgeCommand::Back) => knowledge::back(out),
        Command::Knowledge(KnowledgeCommand::RemoveEngineData) => {
            knowledge::remove_engine_data(out)
        }
        Command::Daemon(DaemonCommand::Run) => unreachable!("handled before the runtime starts"),
        Command::Daemon(DaemonCommand::Start) => daemon::start(out).await,
        Command::Daemon(DaemonCommand::Stop) => daemon::stop(out).await,
        Command::Daemon(DaemonCommand::Status) => daemon::status(out).await,
        Command::Asset(AssetCommand::ApproveUpload(args)) => asset::approve_upload(out, &args),
        Command::Blender(BlenderCommand::Use(args)) => blender::choose(out, &args),
        Command::Op(OpCommand::List) => op::list(out).await,
        Command::Op(OpCommand::Describe(args)) => op::describe(out, args).await,
        Command::Op(OpCommand::Run(args)) => op::run(out, args).await,
        Command::Tool(ToolCommand::List) => op::list_tools(out).await,
        Command::Tool(ToolCommand::Describe(args)) => op::describe_tool(out, args).await,
        Command::Tool(ToolCommand::Run(args)) => op::run_tool(out, args).await,
        Command::Skills(SkillsCommand::Check(args)) => skills::check(out, args),
        Command::Skills(SkillsCommand::List(args)) => skills::list(out, args).await,
        Command::Skills(SkillsCommand::Inspect(args)) => skills::inspect(out, args).await,
        Command::Skills(SkillsCommand::Use(args)) => skills::start_use(out, args).await,
        Command::Skills(SkillsCommand::Read(args)) => skills::read(out, args).await,
        Command::Skills(SkillsCommand::Run(args)) => op::run_for_skill(out, SKILLS_RUN, args).await,
        Command::Skills(SkillsCommand::RunChange(args)) => {
            op::run_for_skill(out, SKILLS_RUN_CHANGE, args).await
        }
        Command::Skills(SkillsCommand::Report(args)) => skills::report_use(out, args).await,
        Command::Skills(SkillsCommand::Index(args)) => skills::index(out, &args),
        Command::Skills(SkillsCommand::Install(args)) => skills::install(out, args).await,
        Command::Skills(SkillsCommand::Update(args)) => skills::update(out, args).await,
        Command::Skills(SkillsCommand::Rollback(args)) => skills::rollback(out, args).await,
        Command::Skills(SkillsCommand::Remove(args)) => skills::remove(out, args).await,
        Command::Mcp(_) => unreachable!("handled before the runtime starts"),
    }
}

/// Help and version go to stdout with exit 0. A usage error exits 2; with `--json` anywhere on
/// the command line it prints one JSON error object instead of clap's text (0008 rule 5).
fn usage_error(err: &clap::Error) -> ExitCode {
    match err.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = err.print();
            ExitCode::SUCCESS
        }
        _ => {
            let json = std::env::args_os().any(|arg| arg == "--json");
            if json {
                let message = err.to_string();
                let message = message.trim_end().to_string();
                Output { json: true }.json(&FrontDoorError::invalid(message).report());
            } else {
                let _ = err.print();
            }
            ExitCode::from(exit::INVALID)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sdk_and_core_name_the_same_config_folder() {
        assert_eq!(
            betterstudio_sdk::frontdoor::studio::CONFIG_DIR,
            betterstudio_core::project::CONFIG_DIR
        );
    }

    /// Decision 0010 rule 18: for every operation the daemon registers, the front doors wait
    /// exactly its descriptor's deadline plus 10 s, so the daemon's own answer always arrives
    /// first. Every operation has a deadline today (stage 4), so none falls back to the usual
    /// 30 s.
    #[test]
    fn read_timeout_agrees_with_every_registered_deadline() {
        use std::time::Duration;
        let operations = betterstudio_core::registry::Registry::builtin().list();
        assert!(!operations.is_empty());
        for d in &operations {
            let deadline = d
                .deadline_seconds
                .unwrap_or_else(|| panic!("{} has no deadline", d.name.as_str()));
            assert_eq!(
                betterstudio_sdk::frontdoor::read_timeout(Some(d)),
                Duration::from_secs(u64::from(deadline) + 10),
                "{} v{}",
                d.name.as_str(),
                d.version.get()
            );
        }
        // `connect` and `doctor` ask for the probe without reading its descriptor first.
        let probe = operations
            .iter()
            .find(|d| d.name.as_str() == "studio.probe");
        let wait = betterstudio_sdk::frontdoor::read_timeout(probe);
        assert_eq!(crate::doctor::PROBE_WAIT, wait);
    }
}
