//! `score-answers`: scores answers to Roblox questions with and without the lookup. See README.md.

use std::cell::Cell;
use std::path::PathBuf;
use std::process::ExitCode;

use betterstudio_roblox_answers::model::{ClaudeCode, Lookup, Model, Settings};
use betterstudio_roblox_answers::rules::Answer;
use betterstudio_roblox_answers::run::{Limits, Progress, RunFolder, judge};
use betterstudio_roblox_answers::score;
use betterstudio_roblox_answers::set::{CheckedSet, Kind};
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;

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
        #[command(flatten)]
        settings: ModelArgs,
        /// How often to ask every question, on each side.
        #[arg(long, default_value_t = score::RUNS)]
        runs: u32,
        /// A Claude Code MCP configuration that names only the lookup's server. Without it, only
        /// the side without the lookup is asked.
        #[arg(long, requires = "lookup_tool")]
        lookup: Option<PathBuf>,
        /// A lookup tool the model may use, such as mcp__betterstudio__knowledge. Can be repeated.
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
        /// Start no new call once this command has cost this many dollars.
        #[arg(long, default_value_t = 5.0)]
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
    #[arg(long, default_value_t = 4)]
    jobs: usize,
    /// Start no new call once the run folder has cost this many dollars. Calls already going can
    /// go over it.
    #[arg(long, default_value_t = 100.0)]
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
    fn limits(&self) -> Limits {
        Limits {
            jobs: self.jobs,
            max_usd: self.max_usd,
        }
    }
}

/// An answer whose right mark is known.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KnownAnswer {
    question: String,
    answer: Answer,
    right: bool,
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
            settings,
            runs,
            lookup,
            lookup_tool,
            calls,
        } => {
            let lookup = lookup
                .map(|path| {
                    let config = std::fs::read_to_string(&path)
                        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
                    Lookup::new(config, lookup_tool)
                })
                .transpose()?;
            let folder = RunFolder::start(&out, &set, settings.settings(), runs, lookup)?;
            let model = ClaudeCode {
                program: calls.claude.clone(),
            };
            Ok(tell("answers", &folder.ask(&model, calls.limits())?))
        }
        Command::Mark { out, calls } => {
            let folder = RunFolder::open_to_mark(&out)?;
            let model = ClaudeCode {
                program: calls.claude.clone(),
            };
            Ok(tell("marks", &folder.mark_all(&model, calls.limits())?))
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
        } => try_marker(&set, &answers, settings.settings(), max_usd, claude),
    }
}

fn tell(what: &str, progress: &Progress) -> ExitCode {
    println!("{} of {} {what} are there.", progress.done, progress.wanted);
    if let Some(failure) = &progress.failure {
        println!("Some calls failed. The last one was {failure}");
    }
    if progress.out_of_money {
        println!("Stopped at the money limit.");
    }
    if progress.done == progress.wanted {
        ExitCode::SUCCESS
    } else {
        println!("Run the same command again to go on.");
        ExitCode::FAILURE
    }
}

fn try_marker(
    set: &std::path::Path,
    answers: &std::path::Path,
    settings: Settings,
    max_usd: f64,
    program: PathBuf,
) -> Result<ExitCode, String> {
    let set = CheckedSet::read(set)?;
    let bytes =
        std::fs::read(answers).map_err(|e| format!("can't read {}: {e}", answers.display()))?;
    let known: Vec<KnownAnswer> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("the answers aren't in the format: line {}", e.line()))?;
    let model = ClaudeCode { program };
    let mut agreed = 0;
    let spent = Cell::new(0.0);
    for (i, one) in known.iter().enumerate() {
        let question = set.set.questions.iter().find(|q| q.id == one.question);
        let question = question.ok_or(format!("answer {} is for no question", i + 1))?;
        let marked = judge(question, &one.answer, |request| {
            if spent.get() >= max_usd {
                return Err("stopped at the money limit".to_owned());
            }
            let result = model.call(&settings, request, None);
            let cost = match &result {
                Ok(reply) => reply.cost_usd,
                Err(failed) => failed.cost_usd,
            };
            spent.set(spent.get() + cost);
            result.map(|r| r.value).map_err(|f| f.message)
        });
        let mark =
            marked.map_err(|e| format!("answer {}: {e}. Cost: ${:.2}", i + 1, spent.get()))?;
        let agrees = mark.right() == one.right;
        agreed += usize::from(agrees);
        println!(
            "{} answer {}: marked {}, {}",
            question.id,
            i + 1,
            if mark.right() { "right" } else { "wrong" },
            if agrees {
                "as it should be"
            } else {
                "NOT AS IT SHOULD BE"
            }
        );
    }
    println!(
        "{agreed} of {} as they should be. Cost: ${:.2}",
        known.len(),
        spent.get()
    );
    Ok(if agreed == known.len() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
