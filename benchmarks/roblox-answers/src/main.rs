//! `score-answers`: scores answers to Roblox questions with and without the lookup. See README.md.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use betterstudio_roblox_answers::model::{ClaudeCode, Lookup, Request, Settings};
use betterstudio_roblox_answers::run::{Limits, MOST_USD, Progress, Purse, RunFolder, Sides};
use betterstudio_roblox_answers::set::{CheckedSet, Kind};
use betterstudio_roblox_answers::{marker, model, score};
use clap::{Args, Parser, Subcommand};

/// Score answers to Roblox questions, with and without BetterStudio's lookup.
#[derive(Parser)]
#[command(name = "score-answers")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check a question set's format. Asks no model.
    Check {
        /// The question set.
        set: PathBuf,
    },
    /// Ask every question. Run it again to go on after a stop.
    Ask {
        /// The question set.
        set: PathBuf,
        /// The run folder, outside every Git repository.
        #[arg(long)]
        out: PathBuf,
        /// A file with a link to every real page, one on each line. Without it an invented link
        /// can't be told from a real one, and there is no verdict.
        #[arg(long)]
        pages: Option<PathBuf>,
        #[command(flatten)]
        settings: ModelArgs,
        /// How often to ask every question, on each side.
        #[arg(long, default_value_t = score::RUNS)]
        runs: u32,
        /// A Claude Code MCP configuration that names only the lookup's server. Without it, only
        /// the side without the lookup is asked. Reports call the lookup by this file's name.
        #[arg(long, requires = "lookup_tool")]
        lookup: Option<PathBuf>,
        /// The same with another search behind it. Then the two searches are compared, and the side
        /// without the lookup isn't asked.
        #[arg(long, requires = "lookup")]
        second_lookup: Option<PathBuf>,
        /// Ask only the side with the lookup.
        #[arg(long, requires = "lookup", conflicts_with = "second_lookup")]
        lookup_only: bool,
        /// A lookup tool the model may use, such as mcp__betterstudio__knowledge. Can be repeated.
        /// Two searches must have the same ones.
        #[arg(long, requires = "lookup")]
        lookup_tool: Vec<String>,
        #[command(flatten)]
        calls: CallArgs,
    },
    /// Mark every answer. Run it again to go on after a stop.
    Mark {
        /// The run folder.
        out: PathBuf,
        #[command(flatten)]
        calls: CallArgs,
    },
    /// Ask and mark once more what the full runs with the lookup missed, when all of those are
    /// marked. It never changes the score. Run it again to go on after a stop.
    Repeat {
        /// The run folder.
        out: PathBuf,
        #[command(flatten)]
        calls: CallArgs,
    },
    /// Show the scores.
    Report {
        /// The run folder.
        out: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Have the marker mark answers whose right marks are known, and compare.
    TryMarker {
        /// The question set.
        set: PathBuf,
        /// The answers, each with its right mark.
        answers: PathBuf,
        #[command(flatten)]
        settings: ModelArgs,
        /// The most this command may cost, in dollars.
        #[arg(long)]
        max_usd: f64,
        /// The Claude Code program.
        #[arg(long, default_value = "claude")]
        claude: PathBuf,
    },
}

#[derive(Args)]
struct ModelArgs {
    /// The full model ID.
    #[arg(long, default_value = "claude-opus-5-6")]
    model: String,
    /// How hard the model thinks: low, medium, high, xhigh or max.
    #[arg(long, default_value = "high")]
    effort: String,
}

#[derive(Args)]
struct CallArgs {
    /// Calls at the same time.
    #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u8).range(1..=16))]
    jobs: u8,
    /// The most the whole run folder may cost, in dollars: what it has cost already counts too.
    #[arg(long)]
    max_usd: f64,
    /// The Claude Code program.
    #[arg(long, default_value = "claude")]
    claude: PathBuf,
}

impl ModelArgs {
    fn settings(self) -> Settings {
        Settings {
            model: self.model,
            effort: self.effort,
        }
    }
}

impl CallArgs {
    /// Claude Code, once it is known to be on a plan and to hold the money limit.
    fn model(&self) -> Result<ClaudeCode, String> {
        let model = ClaudeCode {
            program: self.claude.clone(),
        };
        model.check()?;
        Ok(model)
    }

    fn limits(&self) -> Limits {
        Limits {
            jobs: self.jobs.into(),
            max_usd: self.max_usd,
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<ExitCode, String> {
    match command {
        Command::Check { set } => {
            let set = CheckedSet::read(&set)?;
            println!(
                "The format is right. {} questions:",
                set.set.questions.len()
            );
            for (kind, scored) in Kind::SCORED_SHAPE {
                println!(
                    "  {:<13}{:>3} (the scored set has {scored})",
                    kind.name(),
                    set.count(kind)
                );
            }
            println!("SHA-256 {}", set.sha256);
            Ok(ExitCode::SUCCESS)
        }
        Command::Ask {
            set,
            out,
            pages,
            settings,
            runs,
            lookup,
            second_lookup,
            lookup_only,
            lookup_tool,
            calls,
        } => {
            let read = |path: PathBuf| {
                let config = std::fs::read_to_string(&path)
                    .map_err(|e| format!("can't read {}: {e}", path.display()))?;
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                Lookup::new(name.into_owned(), config, lookup_tool.clone())
            };
            let sides = match (lookup, second_lookup) {
                (Some(first), Some(second)) => Sides::two(read(first)?, read(second)?)?,
                (Some(lookup), None) if lookup_only => Sides::With(read(lookup)?),
                (Some(lookup), None) => Sides::WithAndWithout(read(lookup)?),
                (None, _) => Sides::Without,
            };
            let settings = settings.settings();
            known_price(&settings)?;
            let mut folder = RunFolder::start(&out, &set, pages.as_deref(), settings, runs, sides)?;
            let model = calls.model()?;
            let lookup = folder.plan.sides.with_lookup().next().is_some();
            begin(&mut folder, lookup)?;
            Ok(tell("answers", &folder.ask(&model, calls.limits())?))
        }
        Command::Mark { out, calls } => {
            let mut folder = RunFolder::open_to_mark(&out)?;
            let model = calls.model()?;
            begin(&mut folder, false)?;
            Ok(tell("marks", &folder.mark_all(&model, calls.limits())?))
        }
        Command::Repeat { out, calls } => {
            let mut folder = RunFolder::open_to_mark(&out)?;
            let model = calls.model()?;
            begin(&mut folder, true)?;
            let asked = folder.ask_repeat(&model, calls.limits())?;
            if asked.wanted == 0 {
                println!("Nothing was missed, so there is nothing to repeat.");
                return Ok(ExitCode::SUCCESS);
            }
            let code = tell("repeated answers", &asked);
            if asked.done < asked.wanted {
                return Ok(code);
            }
            let marked = folder.mark_repeat(&model, calls.limits())?;
            Ok(tell("marks for them", &marked))
        }
        Command::Report { out, json } => {
            let report = score::report(&RunFolder::open(&out)?)?;
            if json {
                let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
                println!("{text}");
            } else {
                print!("{}", report.text());
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::TryMarker {
            set,
            answers,
            settings,
            max_usd,
            claude,
        } => try_marker(
            &set,
            &answers,
            &settings.settings(),
            max_usd,
            &ClaudeCode { program: claude },
        ),
    }
}

/// Refuses a model whose calls could cost any amount, before a folder is made for it.
fn known_price(settings: &Settings) -> Result<(), String> {
    model::most_usd(&settings.model, &Request::default(), true).map(|_| ())
}

/// Says what stopping costs, and shows the progress from here on.
fn begin(folder: &mut RunFolder, lookup: bool) -> Result<(), String> {
    let most = model::most_usd(&folder.plan.settings.model, &Request::default(), lookup)?;
    println!(
        "A call can take minutes. Let it finish if you can: if you stop it, every call that is \
         running counts as the most it can cost, about ${most:.2}."
    );
    folder.on_progress = Some(|done, wanted, counted| {
        println!("{done} of {wanted} done, ${counted:.2} counted");
    });
    Ok(())
}

fn tell(what: &str, progress: &Progress) -> ExitCode {
    println!("{} of {} {what} are there.", progress.done, progress.wanted);
    if let Some(failure) = &progress.failure {
        println!("Some calls failed, or their cost isn't known. The last one was {failure}");
    }
    if let Some(short) = progress.out_of_money {
        println!(
            "Stopped at the money limit: ${:.2} is counted, and the next call can cost up to ${:.2}.",
            short.counted_usd, short.next_usd
        );
        let needed = short.needed_usd();
        if needed <= MOST_USD {
            println!("That call needs a --max-usd of at least {needed:.2}.");
        } else {
            println!(
                "Together that is over ${MOST_USD}, the most a run may have, so it ends here."
            );
        }
    }
    if progress.done == progress.wanted {
        return ExitCode::SUCCESS;
    }
    if progress.failure.is_some() && progress.out_of_money.is_none() {
        println!(
            "Find out why first: such a call can count as the most it can cost. Then run the same \
             command again to go on."
        );
    } else if progress.out_of_money.is_none() {
        println!("The rest have no answer to mark yet: run `ask` again first.");
    }
    ExitCode::FAILURE
}

fn try_marker(
    set: &Path,
    answers: &Path,
    settings: &Settings,
    max_usd: f64,
    model: &ClaudeCode,
) -> Result<ExitCode, String> {
    let set = CheckedSet::read(set)?;
    let known = marker::read_answers(answers, &set)?;
    known_price(settings)?;
    let mut purse = Purse::new(max_usd, 0.0)?;
    model.check()?;
    println!(
        "This marks {} answers one by one, which can take minutes, and shows them at the end. It \
         can cost up to ${max_usd:.2}. If you stop it, count all of that as spent.",
        known.len()
    );
    let trial = marker::try_out(&set, &known, settings, &mut purse, model);
    print!("{}", trial.text());
    Ok(if trial.all_as_they_should_be() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
