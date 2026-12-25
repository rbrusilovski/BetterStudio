//! `betterstudio op list|describe|run` (decision 0008 rules 3–5): every registered operation,
//! reachable from the CLI, read-only unless `--write`. `betterstudio tool list|describe|run` (spec
//! §13.3) are the same three for the operations that are tools, and never change anything.
//!
//! `daemon.*` operations need no project: they go over a control connection, which may run only
//! `daemon.*` operations (decision 0006 rules 4 and 8). A control connection may always send
//! `daemon.shutdown`, skipping the "only session open" check (0006 rule 5), so `op run` sends
//! only a read-only `daemon.*` operation the daemon lists, and refuses any other (exit 5), even
//! with `--write`: `betterstudio daemon stop` is the one way to stop the daemon. Every other
//! operation runs in a project session, `read_only` unless `--write`, so the daemon refuses a
//! changing one (exit 5). A change whose connection broke or timed out after it was sent exits 4
//! (the outcome needs a readback), not 3: it may have applied.

use std::io::Read;

use betterstudio_knowledge::lines::wrapped_json;
use betterstudio_protocol::channel::is_control_operation;
use betterstudio_protocol::{
    AccessLevel, ErrorCode, OperationDescriptor, OperationList, Request, SKILLS_RUN_CHANGE,
    SideEffects, Status, ToolFact, ToolLimits,
};
use betterstudio_sdk::client::{Client, ClientError, ControlClient, RawResult};
use betterstudio_sdk::frontdoor::studio::{self, Filled};
use betterstudio_sdk::frontdoor::{
    FrontDoorError, Invocation, asked_descriptor, exit, open_control, open_session, project_folder,
    read_timeout, readback, running, summarize, summarize_for,
};
use serde_json::{Value, json};

use crate::args::{DescribeArgs, ProjectArgs, RunArgs, SkillsRunArgs, ToolRunArgs};
use crate::daemon::address;
use crate::output::{Output, client_name};

/// The operations the daemon lists, through `daemon.operations` on a control connection.
async fn list_operations(control: &mut ControlClient) -> Result<OperationList, FrontDoorError> {
    let request = control.request("daemon.operations", 1, json!({}));
    let result = control
        .call(&request)
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    parse_list(&result.output, &result)
}

/// The operations the daemon lists, through `daemon.operations` in a project session.
pub async fn list_in_session(client: &mut Client) -> Result<OperationList, FrontDoorError> {
    let request = client.request("daemon.operations", 1, json!({}));
    let result = client
        .call(&request)
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    parse_list(&result.output, &result)
}

fn parse_list(
    output: &Option<Value>,
    result: &betterstudio_protocol::OperationResult,
) -> Result<OperationList, FrontDoorError> {
    if result.status != Status::Succeeded {
        return Err(FrontDoorError {
            code: result
                .errors
                .first()
                .map_or(ErrorCode::Internal, |e| e.code),
            message: summarize(result),
            exit: exit::exit_code(result),
            details: None,
        });
    }
    serde_json::from_value(output.clone().unwrap_or_default()).map_err(|err| {
        FrontDoorError::local(format!("the daemon's operation list didn't read: {err}"))
    })
}

async fn control() -> Result<ControlClient, FrontDoorError> {
    let address = address().await?;
    open_control(&address, client_name())
        .await
        .map_err(|err| FrontDoorError::client(&err))
}

/// `name` at `version`, or its newest version when `version` is `None`.
pub fn find<'a>(
    list: &'a OperationList,
    name: &str,
    version: Option<u32>,
) -> Option<&'a OperationDescriptor> {
    list.operations
        .iter()
        .filter(|d| d.name.as_str() == name)
        .filter(|d| version.is_none_or(|v| d.version.get() == v))
        .max_by_key(|d| d.version.get())
}

fn changes_something(descriptor: &OperationDescriptor) -> bool {
    descriptor.side_effects != SideEffects::ReadOnly
}

/// The `snake_case` name of a side-effects class.
pub fn effects_name(effects: SideEffects) -> String {
    serde_json::to_value(effects)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// One line per operation: name, version, side effects and description.
fn line_for(d: &OperationDescriptor) -> String {
    format!(
        "  {} v{}  [{}]  {}",
        d.name.as_str(),
        d.version.get(),
        effects_name(d.side_effects),
        d.description
    )
}

/// `betterstudio op list`.
pub async fn list(out: Output) -> u8 {
    let list = match control().await {
        Ok(mut control) => list_operations(&mut control).await,
        Err(err) => Err(err),
    };
    let list = match list {
        Ok(list) => list,
        Err(err) => return out.fail(&err),
    };
    if out.json {
        out.json(&list);
        return exit::SUCCESS;
    }
    let (read_only, changing): (Vec<_>, Vec<_>) =
        list.operations.iter().partition(|d| !changes_something(d));
    let mut text = String::from("Read-only (op run runs these without --write):\n");
    for d in read_only {
        text.push_str(&line_for(d));
        text.push('\n');
    }
    text.push_str("\nChanges something (op run needs --write):\n");
    for d in changing {
        text.push_str(&line_for(d));
        text.push('\n');
    }
    text.push_str("\nRun `betterstudio op describe <name>` for one operation's schemas.");
    out.human(&text);
    exit::SUCCESS
}

/// `betterstudio tool list`: with `--json`, the daemon's operation list with only the tools in it.
pub async fn list_tools(out: Output) -> u8 {
    let list = match control().await {
        Ok(mut control) => list_operations(&mut control).await,
        Err(err) => Err(err),
    };
    let mut list = match list {
        Ok(list) => list,
        Err(err) => return out.fail(&err),
    };
    list.operations.retain(|d| d.is_a_tool());
    if out.json {
        out.json(&list);
        return exit::SUCCESS;
    }
    if list.operations.is_empty() {
        out.human("The daemon has no tools.");
        return exit::SUCCESS;
    }
    let mut text = String::new();
    for d in &list.operations {
        let needs = d.tool.as_ref().map(|t| names(&t.needs)).unwrap_or_default();
        text.push_str(&format!(
            "  {} v{}  [needs: {needs}]  {}\n",
            d.name.as_str(),
            d.version.get(),
            d.description
        ));
    }
    text.push_str("\nRun `betterstudio tool describe <name>` for one tool's limits and schemas.");
    out.human(&text);
    exit::SUCCESS
}

/// The names of what a tool needs or changes, or `nothing`.
fn names(facts: &[ToolFact]) -> String {
    if facts.is_empty() {
        return "nothing".into();
    }
    let names: Vec<&str> = facts.iter().map(|fact| fact.name.as_str()).collect();
    names.join(", ")
}

/// The refusal of a `tool` command for an operation that isn't one.
fn not_a_tool(name: &str) -> FrontDoorError {
    FrontDoorError::invalid(format!(
        "{name} is an operation but not a tool: use `betterstudio op` for it, or see `betterstudio \
         tool list`"
    ))
}

/// `betterstudio op describe <name>`.
pub async fn describe(out: Output, args: DescribeArgs) -> u8 {
    describe_one(out, args, false).await
}

/// `betterstudio tool describe <name>`.
pub async fn describe_tool(out: Output, args: DescribeArgs) -> u8 {
    describe_one(out, args, true).await
}

async fn describe_one(out: Output, args: DescribeArgs, only_tools: bool) -> u8 {
    let list = match control().await {
        Ok(mut control) => list_operations(&mut control).await,
        Err(err) => Err(err),
    };
    let list = match list {
        Ok(list) => list,
        Err(err) => return out.fail(&err),
    };
    let (kind, command) = if only_tools {
        ("tool", "tool")
    } else {
        ("operation", "op")
    };
    let Some(descriptor) = find(&list, &args.name, args.version) else {
        let err = FrontDoorError {
            code: ErrorCode::UnknownOperation,
            message: format!(
                "the daemon offers no {kind} {}{}; run `betterstudio {command} list`",
                args.name,
                args.version
                    .map(|v| format!(" version {v}"))
                    .unwrap_or_default()
            ),
            exit: exit::INVALID,
            details: None,
        };
        return out.fail(&err);
    };
    if only_tools && !descriptor.is_a_tool() {
        return out.fail(&not_a_tool(&args.name));
    }
    if out.json {
        out.json(descriptor);
        return exit::SUCCESS;
    }
    out.human(&describe_text(descriptor));
    exit::SUCCESS
}

/// One operation described for people: what `op describe` prints, and the text of the MCP
/// server's `describe_operation` result.
pub fn describe_text(d: &OperationDescriptor) -> String {
    let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default();
    format!(
        "{} v{}\n{}\n\nside effects: {}{}\naccess needed: {}\nneeds a person's approval for each run: {}\n\
         duration: {}{}\ncost: {}\nneeds Studio open: {}\n{}\ninput schema:\n{}\n\noutput schema:\n{}",
        d.name.as_str(),
        d.version.get(),
        d.description,
        effects_name(d.side_effects),
        if changes_something(d) {
            " (op run needs --write)"
        } else {
            ""
        },
        serde_json::to_value(d.required_access)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
        if d.needs_approval { "yes" } else { "no" },
        serde_json::to_value(d.duration)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
        deadline_text(d),
        d.cost,
        if d.needs_editor { "yes" } else { "no" },
        tool_text(d),
        pretty(&d.input_schema),
        pretty(&d.output_schema),
    )
}

/// What a tool adds to [`describe_text`]: what it needs and can leave behind, and its limits.
/// Empty for any other operation.
pub fn tool_text(d: &OperationDescriptor) -> String {
    let Some(tool) = &d.tool else {
        return String::new();
    };
    let each = |facts: &[ToolFact]| {
        if facts.is_empty() {
            return " nothing".to_string();
        }
        let lines = facts.iter();
        let lines = lines.map(|fact| format!("\n    {}: {}", fact.name, fact.description));
        lines.collect::<String>()
    };
    let ToolLimits {
        time_seconds,
        file_bytes,
        answer_bytes,
    } = tool.limits;
    let files = file_bytes
        .map(|bytes| format!("; files up to {bytes} bytes"))
        .unwrap_or_default();
    format!(
        "  needs:{}\n  can leave behind:{}\n  limits: {time_seconds} s to finish{files}; \
         answers up to {answer_bytes} bytes, bigger ones are saved to a file\n",
        each(&tool.needs),
        each(&tool.changes),
    )
}

/// The descriptor's deadline as `op describe` and the MCP tool descriptions show it (decision
/// 0010 rule 16): `; answers within N s`, or nothing when it has none.
pub fn deadline_text(d: &OperationDescriptor) -> String {
    d.deadline_seconds
        .map(|s| format!("; answers within {s} s"))
        .unwrap_or_default()
}

/// Reads `--input`: a JSON object, `@file`, or `@-` for stdin; `{}` when absent. A byte-order mark
/// at the start is skipped: Windows PowerShell 5.1 writes one into a UTF-8 file.
///
/// `tool run` also takes a file's name without the `@`, as spec §13.3 writes it. What is JSON, or
/// starts as an object, is never taken for a name: a project from someone else could hold a file
/// called `{}`.
fn read_input(given: Option<&str>, only_tools: bool) -> Result<Value, FrontDoorError> {
    let Some(given) = given else {
        return Ok(json!({}));
    };
    let typed = given.trim_start_matches('\u{feff}').trim_start();
    let is_name = only_tools
        && !given.starts_with(['@', '\u{feff}'])
        && !typed.starts_with('{')
        && serde_json::from_str::<serde::de::IgnoredAny>(typed).is_err();
    if is_name && !std::path::Path::new(given).is_file() {
        return Err(FrontDoorError::invalid(format!(
            "--input is a JSON object or a file that holds one, and there is no file {given:?}"
        )));
    }
    let text = match given.strip_prefix('@').or(is_name.then_some(given)) {
        Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|err| FrontDoorError::invalid(format!("couldn't read stdin: {err}")))?;
            text
        }
        Some(file) => std::fs::read_to_string(file).map_err(|err| {
            FrontDoorError::invalid(format!("couldn't read the input file: {err}"))
        })?,
        None => given.to_string(),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let value: Value = serde_json::from_str(text)
        .map_err(|err| FrontDoorError::invalid(format!("--input isn't valid JSON: {err}")))?;
    if !value.is_object() {
        return Err(FrontDoorError::invalid("--input must be a JSON object"));
    }
    Ok(value)
}

/// `betterstudio op run <name>`.
pub async fn run(out: Output, args: RunArgs) -> u8 {
    match run_inner(out, args, false).await {
        Ok(code) => code,
        Err(err) => out.fail(&err),
    }
}

/// `betterstudio tool run <name>`: `op run`, for a tool.
pub async fn run_tool(out: Output, args: ToolRunArgs) -> u8 {
    let args = RunArgs {
        name: args.name,
        version: args.version,
        input: args.input,
        dry_run: args.dry_run,
        expected_revision: None,
        idempotency_key: None,
        write: args.write,
        project: args.project,
    };
    match run_inner(out, args, true).await {
        Ok(code) => code,
        Err(err) => out.fail(&err),
    }
}

/// Runs a changing operation for a command of its own, such as `skills remove`.
pub(crate) async fn run_change(
    out: Output,
    name: &str,
    input: &Value,
    dry_run: bool,
    project: ProjectArgs,
) -> u8 {
    run(out, for_command(name, input, dry_run, true, project)).await
}

fn for_command(
    name: &str,
    input: &Value,
    dry_run: bool,
    write: bool,
    project: ProjectArgs,
) -> RunArgs {
    RunArgs {
        name: name.into(),
        version: None,
        input: Some(input.to_string()),
        dry_run,
        expected_revision: None,
        idempotency_key: None,
        write,
        project,
    }
}

/// Runs a tool for a skill, with `name`, which is one of the two operations that do.
pub(crate) async fn run_for_skill(out: Output, name: &str, args: SkillsRunArgs) -> u8 {
    // As `tool run` reads it.
    let input = match read_input(args.input.as_deref(), true) {
        Ok(input) => input,
        Err(err) => return out.fail(&err),
    };
    let mut all = json!({ "use": args.use_id, "tool": args.tool, "input": input });
    if let Some(skill) = args.skill {
        all["skill"] = json!(skill);
    }
    let write = name == SKILLS_RUN_CHANGE;
    run(
        out,
        for_command(name, &all, args.dry_run, write, args.project),
    )
    .await
}

async fn run_inner(out: Output, args: RunArgs, only_tools: bool) -> Result<u8, FrontDoorError> {
    let input = read_input(args.input.as_deref(), only_tools)?;
    // Without --version, the newest version the daemon lists (decision 0010 rule 8, Rik's call
    // 2026-12-17), as `op describe` does; 1 only until the list says otherwise.
    let mut invocation = Invocation::new(&args.name, args.version.unwrap_or(1), input)?
        .with_expected_revision(args.expected_revision.as_deref())?
        .with_idempotency_key(args.idempotency_key.as_deref())?;
    invocation.dry_run = args.dry_run;

    if !only_tools && is_control_operation(&args.name) {
        return run_daemon_operation(out, &mut invocation, args.version).await;
    }

    let folder = project_folder(args.project.project.as_deref())?;
    let access = if args.write {
        AccessLevel::ReadWrite
    } else {
        AccessLevel::ReadOnly
    };
    let address = address().await?;
    let mut client = open_session(&address, &folder, access, client_name()).await?;
    let granted = client.welcome().access;

    // The descriptor gives the newest version when none was asked for, the deadline to wait
    // for (decision 0010 rule 18), whether a remembered studio_id is filled, and in a
    // read_write session whether the request changes something.
    let list = list_in_session(&mut client).await?;
    let descriptor = find(&list, &args.name, args.version).cloned();
    if let Some(d) = &descriptor {
        if only_tools && !d.is_a_tool() {
            return Err(not_a_tool(&args.name));
        }
        invocation.version = d.version;
    }
    // Only a listed operation that isn't read_only, in a session that may change things, can
    // have applied when its connection breaks: the daemon refuses a change in a read_only
    // session and answers an operation it doesn't list with an error.
    let changing =
        granted == AccessLevel::ReadWrite && descriptor.as_ref().is_some_and(changes_something);

    let asked = asked_descriptor(&invocation, descriptor.as_ref(), &list.operations);
    let mut filled = Filled::Given;
    if !invocation.names_studio() {
        let needs = asked.is_some_and(studio::fills_studio_id);
        let choice = if needs {
            studio::read_choice(&folder)?
        } else {
            None
        };
        filled = studio::fill_studio_id(&mut invocation, asked, choice.as_ref());
    }
    if filled == Filled::NoChoice {
        out.note(studio::CHOOSE_FIRST);
    }

    let request = invocation.to_request(&client);
    // A change whose connection broke or timed out after sending may have applied: exit 4, with
    // the read that settles it (Rik's call, 2026-12-16; decision 0010 rule 20). The CLI never
    // sends it again. A read stays exit 3.
    // Wait as long as the daemon may take: the operation's deadline plus 10 s (rule 18).
    let answer = match &descriptor {
        Some(own) if own.tool.is_some() => {
            let tool = asked.unwrap_or(own);
            run_until_ctrl_c(out, &mut client, &request, own, tool, changing).await?
        }
        _ => {
            let wait = read_timeout(descriptor.as_ref());
            client.call_raw_within(&request, wait).await
        }
    };
    let raw = answer.map_err(|err| {
        FrontDoorError::after_sending(&err, &args.name, &invocation.input, changing)
    })?;
    let hint = matches!(filled, Filled::FromChoice(_))
        && raw.result.errors.first().is_some_and(studio::is_gone);
    // Of the tools, only one that changes something needs --write, whichever command runs it.
    // Whoever may already write learns why not.
    let only_reads = descriptor
        .as_ref()
        .map_or(only_tools, |d| d.tool.is_some() && !changes_something(d));
    let more = match (only_reads, args.write) {
        (true, _) => "",
        (false, false) => " (pass --write to change anything)",
        (false, true) => {
            " (this project allows no more: `max_access` in .betterstudio/project.json)"
        }
    };
    print_result(out, &raw, Some((granted, more)), hint, descriptor.as_ref());
    Ok(exit::exit_code(&raw.result))
}

/// Runs `tool`, by itself or for a skill through the operation `own`, saying on stderr every few seconds that it still runs. Ctrl-C cancels it, and its
/// result then says how it ended (decision 0017); a second Ctrl-C leaves without that. If this
/// program is ended in any other way, its connection closes, which cancels the tool too.
async fn run_until_ctrl_c(
    out: Output,
    client: &mut Client,
    request: &Request,
    own: &OperationDescriptor,
    tool: &OperationDescriptor,
    changing: bool,
) -> Result<Result<RawResult, ClientError>, FrontDoorError> {
    async fn ctrl_c() {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
    let name = tool.name.as_str();
    let cancel = async {
        ctrl_c().await;
        out.note(&format!(
            "stopping {name}; press Ctrl-C again to leave without waiting"
        ));
    };
    let again = async {
        ctrl_c().await;
        ctrl_c().await;
    };
    let tell = async |progress: running::Progress| out.note(&progress.to_string());
    tokio::select! {
        biased;
        answer = running::call_tool(client, request, own, tool, cancel, tell) => Ok(answer),
        () = again => {
            let mut message = format!(
                "left before the daemon said how {name} ended; leaving cancels it, if it was still \
                 running"
            );
            if changing {
                message.push_str(&format!(
                    ", but {}. Before trying it again, {}.",
                    readback::what_may_be(name),
                    readback::unknown_outcome_hint(own.name.as_str(), &request.input)
                ));
            }
            Err(FrontDoorError {
                code: ErrorCode::NotConnected,
                message,
                exit: if changing {
                    exit::NEEDS_READBACK
                } else {
                    exit::DAEMON_UNREACHABLE
                },
                details: None,
            })
        }
    }
}

/// A `daemon.*` operation over a control connection. Only a read-only one the daemon lists is
/// sent, `--write` or not: a control connection skips the "only session open" check that guards
/// `daemon.shutdown` from a project session (decision 0006 rule 5), so stopping the daemon is
/// left to `betterstudio daemon stop`, which a person runs on purpose.
async fn run_daemon_operation(
    out: Output,
    invocation: &mut Invocation,
    asked: Option<u32>,
) -> Result<u8, FrontDoorError> {
    let mut control = control().await?;
    let list = list_operations(&mut control).await?;
    let found = find(&list, invocation.operation.as_str(), asked);
    if let Some(d) = found {
        invocation.version = d.version;
    }
    let name = invocation.operation.as_str();
    let version = invocation.version.get();
    let refusal = match found {
        Some(d) if !changes_something(d) => None,
        Some(d) => Some(format!(
            "op run doesn't run {name} v{version}: it changes the daemon ({}); \
             to stop the daemon, run `betterstudio daemon stop`",
            effects_name(d.side_effects)
        )),
        None => Some(format!(
            "op run doesn't run {name} v{version}: the daemon doesn't list it, so it can't be \
             shown to only read; to stop the daemon, run `betterstudio daemon stop`"
        )),
    };
    if let Some(message) = refusal {
        return Err(FrontDoorError {
            code: ErrorCode::PermissionDenied,
            message,
            exit: exit::REFUSED,
            details: None,
        });
    }
    let request = invocation.to_control_request(&control);
    let raw = control
        .call_raw_within(&request, read_timeout(found))
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    print_result(out, &raw, None, false, found);
    Ok(exit::exit_code(&raw.result))
}

/// Prints a result: with `--json`, the envelope exactly as the daemon sent it; otherwise the
/// session's access, with what `granted` adds to a `read_only` one, and the summary.
fn print_result(
    out: Output,
    raw: &RawResult,
    granted: Option<(AccessLevel, &str)>,
    choose_again: bool,
    descriptor: Option<&OperationDescriptor>,
) {
    if choose_again {
        out.note(studio::CHOOSE_AGAIN);
    }
    if out.json {
        out.line(&raw.text);
        return;
    }
    let mut text = String::new();
    if let Some((access, more)) = granted {
        text.push_str(&match access {
            AccessLevel::ReadOnly => format!("session: read_only{more}\n"),
            AccessLevel::ReadWrite => "session: read_write\n".into(),
        });
    }
    let summary = summarize_for(&raw.result, descriptor);
    // Pages that anyone can have written are in these.
    if raw.result.operation.name.as_str().starts_with("knowledge.") {
        text.push_str(&wrapped_json(&summary));
    } else {
        text.push_str(&summary);
    }
    out.human(&text);
}
