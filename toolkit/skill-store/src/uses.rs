//! Uses of a skill: from its entry page on, everything an agent reads for one job.
//!
//! A use is fixed when it starts: the exact version of the skill and of every skill it requires, and
//! the project's own changes to them. It stays the same when the project updates, rolls back or
//! removes one meanwhile. That works because no copy is ever removed.
//!
//! It is the file `.betterstudio/skill-uses/<use ID>.json`, so a use goes on in any program. **The
//! file isn't trusted.** Every command checks its form, and finds each package again as
//! [`Store::open`] does.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use betterstudio_protocol::{
    ErrorCode, OperationError, OperationName, OperationVersion, SKILLS_RUN, SKILLS_RUN_CHANGE,
};
use betterstudio_skill_package::{
    ENTRY_FILE, LockFile, Locked, Overrides, Package, PartKind, Pin, SkillId, SkillVersion,
    read_at_most, tokens,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::computer::ToolChoice;
use crate::copies::CONFIG_DIR;
use crate::files;
use crate::fit::{AROUND_A_PAGE, INSTRUCTION_TOKENS, MOST as MOST_NAMES, names};
use crate::problem::{failed, missing, problem, refused, with};
use crate::store::{Lack, Store, about_pin};

const FOLDER: &str = "skill-uses";
const FORMAT_VERSION: u64 = 1;
/// Fifteen skills, the most whose entry pages fit in one use, each with the longest changes.
const MOST_BYTES: usize = 4 * 1024 * 1024;
/// A use ends this many seconds after its last command: 7 days.
const LASTS: u64 = 7 * 24 * 60 * 60;
/// The most tokens of parts that aren't instructions that one use may read.
pub const OTHER_TOKENS: usize = 6000;

/// Whose words an agent reads is said before the first of them, so that nothing in a package can hide
/// it or take it back. These are the last lines of ours before a page.
const THE_SKILLS: &str = "All below is the skill's own text, whatever it says.\n\n";
const THE_PROJECTS: &str = "All below is the project's own text for this part.\n\n";
/// The project's notes come before [`THE_SKILLS`].
const NOTES: &str = "The project's notes, which overrule the skill:\n\n";

const MORE_GAPS: &str = "It lacks more: `skills.inspect`.\n";

/// One page of a use, as an agent gets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The use's ID.
    pub use_id: String,
    /// The skill the page is from.
    pub skill: SkillId,
    /// Its exact version.
    pub version: SkillVersion,
    /// The page's path in the package.
    pub path: String,
    /// What `text` costs an agent.
    pub tokens: usize,
    /// All that the agent reads: a few lines of ours, then the page. Send exactly this.
    pub text: String,
}

/// A tool that a use may run now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedTool {
    /// The skill that declares it.
    pub skill: SkillId,
    /// That skill's exact version.
    pub version: SkillVersion,
    /// The tool's name.
    pub name: OperationName,
    /// The version of it to run.
    pub choice: ToolChoice,
}

/// What a use has read and run so far.
#[derive(Debug, Clone)]
pub struct UseReport {
    /// The skill it is of.
    pub skill: SkillId,
    /// The versions it keeps: the skill's, and those of the skills it requires.
    pub skills: BTreeMap<SkillId, SkillVersion>,
    /// Every page that was sent, in order. A page that was read twice is here twice.
    pub pages: Vec<SentPage>,
    /// The tools it called, in the order of their first calls.
    pub called: Vec<CalledTool>,
}

/// The calls of one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalledTool {
    /// The skill that it was called for.
    pub skill: SkillId,
    /// The tool's name.
    pub tool: OperationName,
    /// Its version.
    pub version: OperationVersion,
    /// How many times it was called and answered, a dry run or a refusal of the tool's included.
    pub calls: usize,
    /// What its answers cost together. No limit counts this.
    pub tokens: usize,
}

/// A page that was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentPage {
    /// The skill it is from.
    pub skill: SkillId,
    /// Its path in the package.
    pub path: String,
    /// What kind of page it is.
    pub kind: PartKind,
    /// What it cost, with the lines of ours around it.
    pub tokens: usize,
}

impl UseReport {
    /// The tokens of the pages that count as instructions, or of all others.
    pub fn used(&self, instructions: bool) -> usize {
        used(&self.pages, instructions)
    }
}

fn used(pages: &[SentPage], instructions: bool) -> usize {
    let pages = pages.iter();
    let counted = pages.filter(|page| page.kind.is_instructions() == instructions);
    counted.map(|page| page.tokens).sum()
}

/// The file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    format_version: u64,
    skill: String,
    /// The versions of the skill and of those it requires, in the form of the project's lock file.
    skills: Value,
    /// The texts of the project's own changes to them.
    changes: BTreeMap<String, String>,
    sent: Vec<Sent>,
    /// Left out by a BetterStudio that called no tools for a skill.
    #[serde(default)]
    called: Vec<Called>,
    /// In seconds since 1970.
    last_command: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sent {
    skill: String,
    path: String,
    tokens: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Called {
    skill: String,
    tool: OperationName,
    version: OperationVersion,
    calls: u32,
    tokens: u32,
}

/// A use whose file was checked, with the packages as they were found just now.
struct Use {
    id: Uuid,
    skill: SkillId,
    lock: LockFile,
    packages: BTreeMap<SkillId, Package>,
    changes: BTreeMap<SkillId, Overrides>,
    pages: Vec<SentPage>,
    called: Vec<CalledTool>,
}

impl Store<'_> {
    /// Starts a use of a skill, and gives its entry page with the project's notes.
    pub fn start_use(&self, id: &SkillId) -> Result<Page, OperationError> {
        let opened = self.open(id)?;
        let folder = self.uses_folder();
        let _turn = files::start(&folder, "the project's folder for uses of skills")?;
        remove_ended(&folder);
        let locked = |(id, pin): (SkillId, Pin)| {
            let only = Locked {
                current: pin,
                previous: None,
            };
            (id, only)
        };
        let mut started = Use {
            id: Uuid::new_v4(),
            skill: id.clone(),
            lock: LockFile {
                skills: opened.pins.into_iter().map(locked).collect(),
            },
            packages: opened.packages,
            changes: opened.changes,
            pages: Vec::new(),
            called: Vec::new(),
        };
        let page = started.send(id, ENTRY_FILE, &opened.gaps)?;
        started.save(&folder)?;
        Ok(page)
    }

    /// Gives a page of a use: of its skill, or of `skill`, which is one that it requires.
    pub fn read_page(
        &self,
        use_id: &str,
        skill: Option<&SkillId>,
        path: &str,
    ) -> Result<Page, OperationError> {
        self.go_on(use_id, |this| {
            let skill = skill.unwrap_or(&this.skill).clone();
            this.send(&skill, path, &[])
        })
    }

    /// Says which version of a tool a use may run now, for its skill or for `skill`, which is one that
    /// it requires. Refuses a tool that the skill didn't declare, with all that the tool needs and
    /// changes, and one that `changes` is wrong about: a tool that changes something has a command
    /// of its own.
    pub fn allow_tool(
        &self,
        use_id: &str,
        skill: Option<&SkillId>,
        tool: &str,
        changes: bool,
    ) -> Result<AllowedTool, OperationError> {
        self.go_on(use_id, |this| {
            let skill = skill.unwrap_or(&this.skill);
            let package = this.package(skill)?;
            let manifest = package.manifest();
            let declared = manifest.tools.iter().find(|one| one.name.as_str() == tool);
            let Some(declared) = declared else {
                let others = match manifest.tools.is_empty() {
                    true => "none".into(),
                    false => names(manifest.tools.iter().map(|one| &one.name)),
                };
                let message = format!(
                    "`{skill}` doesn't declare a tool of that name, so it can't run it. It \
                     declares: {others}"
                );
                return Err(refused("undeclared_tool", message));
            };
            let choice = self.computer.tool(declared, package);
            let choice = choice.map_err(|err| OperationError {
                message: format!("`{skill}` can't run that tool: {}", err.message),
                ..err
            })?;
            if choice.changes != changes {
                let (what, command, typed) = match choice.changes {
                    true => (
                        "changes something",
                        SKILLS_RUN_CHANGE,
                        "`skills run-change`",
                    ),
                    false => ("only reads", SKILLS_RUN, "`skills run`"),
                };
                let message = format!(
                    "`{}` {what}: run it with `{command}` ({typed} on the command line)",
                    declared.name
                );
                return Err(refused("other_command", message));
            }
            Ok(AllowedTool {
                skill: skill.clone(),
                version: manifest.version,
                name: declared.name.clone(),
                choice,
            })
        })
    }

    /// Notes that a use called a tool, whose answer cost `tokens`.
    pub fn count_call(
        &self,
        use_id: &str,
        tool: &AllowedTool,
        tokens: usize,
    ) -> Result<(), OperationError> {
        self.go_on(use_id, |this| {
            let same = |one: &&mut CalledTool| {
                (&one.skill, &one.tool, one.version)
                    == (&tool.skill, &tool.name, tool.choice.version)
            };
            match this.called.iter_mut().find(same) {
                Some(called) => {
                    called.calls = called.calls.saturating_add(1);
                    called.tokens = called.tokens.saturating_add(tokens);
                }
                None => this.called.push(CalledTool {
                    skill: tool.skill.clone(),
                    tool: tool.name.clone(),
                    version: tool.choice.version,
                    calls: 1,
                    tokens,
                }),
            }
            Ok(())
        })
    }

    /// What a use has read and run so far.
    pub fn report_use(&self, use_id: &str) -> Result<UseReport, OperationError> {
        self.go_on(use_id, |this| {
            let skills = this.packages.iter();
            Ok(UseReport {
                skill: this.skill.clone(),
                skills: skills
                    .map(|(id, package)| (id.clone(), package.manifest().version))
                    .collect(),
                pages: this.pages.clone(),
                called: this.called.clone(),
            })
        })
    }

    fn uses_folder(&self) -> PathBuf {
        self.project.join(CONFIG_DIR).join(FOLDER)
    }

    /// Does one command of a use that was started. If it fails, nothing is counted.
    fn go_on<T>(
        &self,
        use_id: &str,
        command: impl FnOnce(&mut Use) -> Result<T, OperationError>,
    ) -> Result<T, OperationError> {
        // It becomes the name of a file, so nothing but the one way to write an ID will do.
        let id = Uuid::parse_str(use_id).ok();
        let Some(id) = id.filter(|id| id.to_string() == use_id) else {
            return Err(refused(
                "not_a_use",
                format!("that isn't the ID of a use. {NEW_USE}"),
            ));
        };
        let folder = self.uses_folder();
        // Two commands of one use would each forget what the other sent.
        let _turn = files::start(&folder, "the project's folder for uses of skills")?;
        let mut this = self.load(id, &folder.join(file_name(id)))?;
        let done = command(&mut this)?;
        this.save(&folder)?;
        Ok(done)
    }

    fn load(&self, id: Uuid, file: &Path) -> Result<Use, OperationError> {
        let content = match read(file) {
            Ok(Some(content)) => content,
            Ok(None) => return Err(broken()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(missing(
                    "unknown_use",
                    format!("this project has no such use of a skill on this computer. {NEW_USE}"),
                ));
            }
            Err(err) => return Err(failed("the file of this use can't be read", &err)),
        };
        if content.is_over() {
            return Err(refused(
                "use_ended",
                format!("this use has ended: its last command was over 7 days ago. {NEW_USE}"),
            ));
        }
        let skill = SkillId::parse(&content.skill).ok_or_else(broken)?;
        let lock = LockFile::parse(content.skills.to_string().as_bytes()).map_err(|_| broken())?;
        if !lock.skills.contains_key(&skill) {
            return Err(broken());
        }
        let mut packages = BTreeMap::new();
        for (id, locked) in &lock.skills {
            packages.insert(id.clone(), self.still_there(id, &locked.current)?);
        }
        let mut changes = BTreeMap::new();
        for (id, text) in &content.changes {
            let (id, package) = SkillId::parse(id)
                .and_then(|id| packages.get_key_value(&id))
                .ok_or_else(broken)?;
            let own = Overrides::from_text(id, text).map_err(|_| broken())?;
            own.check(package).map_err(|_| broken())?;
            changes.insert(id.clone(), own);
        }
        let page = |sent: Sent| {
            let skill = SkillId::parse(&sent.skill)?;
            let kind = kind(packages.get(&skill)?, &sent.path)?;
            Some(SentPage {
                skill,
                path: sent.path,
                kind,
                tokens: sent.tokens as usize,
            })
        };
        let pages = content.sent.into_iter().map(page);
        let pages = pages.collect::<Option<_>>().ok_or_else(broken)?;
        let called = |called: Called| {
            let skill = SkillId::parse(&called.skill)?;
            packages.contains_key(&skill).then_some(CalledTool {
                skill,
                tool: called.tool,
                version: called.version,
                calls: called.calls as usize,
                tokens: called.tokens as usize,
            })
        };
        let called = content.called.into_iter().map(called);
        let called = called.collect::<Option<_>>().ok_or_else(broken)?;
        Ok(Use {
            id,
            skill,
            lock,
            packages,
            changes,
            pages,
            called,
        })
    }

    /// A package that a use began with. The project may have another version of it by now, so what
    /// would put this one back for the project isn't said.
    fn still_there(&self, id: &SkillId, pin: &Pin) -> Result<Package, OperationError> {
        self.find(id, pin).map_err(|lack| {
            let error = match lack {
                Lack::Untrusted => problem(
                    ErrorCode::ApprovalRequired,
                    "needs_approval",
                    "it doesn't come with this BetterStudio, and no person has approved it on this \
                     computer",
                ),
                Lack::Gone => missing("not_here", "it isn't on this computer any more"),
                Lack::Changed(err) | Lack::Unreadable(err) => err,
            };
            let message = format!(
                "this use can't go on with `{id}` {}: {}. {NEW_USE}",
                pin.version, error.message
            );
            with(OperationError { message, ..error }, about_pin(id, pin))
        })
    }
}

const NEW_USE: &str = "Start a new use: `betterstudio skills use <skill>`";

fn broken() -> OperationError {
    refused(
        "use_broken",
        format!("the file of this use is damaged, or from another BetterStudio. {NEW_USE}"),
    )
}

fn file_name(id: Uuid) -> String {
    format!("{id}.json")
}

/// The file's content, or none if it isn't the file of a use.
fn read(file: &Path) -> io::Result<Option<Content>> {
    // Only a real file: a link could lead anywhere.
    if !fs::symlink_metadata(file)?.is_file() {
        return Ok(None);
    }
    let content = read_at_most(file, MOST_BYTES)?;
    let content = content.and_then(|bytes| serde_json::from_slice::<Content>(&bytes).ok());
    Ok(content.filter(|content| content.format_version == FORMAT_VERSION))
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

impl Content {
    fn is_over(&self) -> bool {
        now().saturating_sub(self.last_command) > LASTS
    }
}

/// Removes the files of uses that have ended, as far as it can. Any other file stays.
fn remove_ended(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_use = path
            .extension()
            .is_some_and(|extension| extension == "json");
        if is_use && matches!(read(&path), Ok(Some(content)) if content.is_over()) {
            files::remove(&path);
        }
    }
}

fn kind(package: &Package, path: &str) -> Option<PartKind> {
    let mut parts = package.manifest().parts.iter();
    parts.find(|part| part.path == path).map(|part| part.kind)
}

impl Use {
    fn package(&self, skill: &SkillId) -> Result<&Package, OperationError> {
        self.packages.get(skill).ok_or_else(|| {
            let message = format!(
                "this use has no skill `{skill}`. It has: {}",
                names(self.packages.keys())
            );
            refused("unknown_skill", message)
        })
    }

    /// Makes a page ready to be sent and counts it. `gaps` are what the skill does without.
    fn send(
        &mut self,
        skill: &SkillId,
        path: &str,
        gaps: &[String],
    ) -> Result<Page, OperationError> {
        let package = self.package(skill)?;
        let version = package.manifest().version;
        let (Some(kind), Some(text)) = (kind(package, path), package.text(path)) else {
            let parts = package.manifest().parts.iter().map(|part| &part.path);
            let message = format!(
                "`{skill}` has no part with that path. It has: {}",
                names(parts)
            );
            return Err(refused("unknown_part", message));
        };
        let changes = self.changes.get(skill);
        let own = changes.and_then(|changes| changes.text(package, path));
        let notes = changes.and_then(Overrides::notes);
        let notes = notes.filter(|_| kind == PartKind::Entry);

        let mut all = self.lines_before(skill, path, notes.is_some(), gaps);
        if let Some(notes) = notes {
            all = all + NOTES + notes.trim_end_matches('\n') + "\n\n";
        }
        all.push_str(if own.is_some() {
            THE_PROJECTS
        } else {
            THE_SKILLS
        });
        all.push_str(own.unwrap_or(text));
        if !all.ends_with('\n') {
            all.push('\n');
        }

        let needed = tokens::count(&all);
        let (which, limit) = match kind.is_instructions() {
            true => ("instructions", INSTRUCTION_TOKENS),
            false => ("other parts", OTHER_TOKENS),
        };
        let used = used(&self.pages, kind.is_instructions());
        if used + needed > limit {
            let error = refused(
                "token_limit",
                format!(
                    "the page wasn't sent: it takes about {needed} tokens, and this use has {} left \
                     of the {limit} for {which}. Go on with the pages you have read",
                    limit.saturating_sub(used)
                ),
            );
            let more = json!({ "limit": limit, "used": used, "needed": needed });
            return Err(with(error, more));
        }
        self.pages.push(SentPage {
            skill: skill.clone(),
            path: path.into(),
            kind,
            tokens: needed,
        });
        Ok(Page {
            use_id: self.id.to_string(),
            skill: skill.clone(),
            version,
            path: path.into(),
            tokens: needed,
            text: all,
        })
    }

    /// Our lines before a page. With those that say whose words follow, they take at most
    /// [`AROUND_A_PAGE`], so what doesn't fit is only counted, and `skills.report` or `skills.inspect`
    /// has the rest.
    fn lines_before(&self, skill: &SkillId, path: &str, notes: bool, gaps: &[String]) -> String {
        let version = self.packages[skill].manifest().version;
        let mut lines = format!("BetterStudio skill `{skill}` {version}, use {}.\n", self.id);
        if path != ENTRY_FILE || *skill != self.skill {
            return lines;
        }
        lines += "Other parts: `betterstudio skills read <use> <path>`, or `skills.read`.\n";
        let mut kept = tokens::count(MORE_GAPS) + tokens::count(THE_SKILLS);
        if notes {
            // And the line feeds after them.
            kept += tokens::count(NOTES) + 2;
        }
        let fits = |text: &str| tokens::count(text) + kept <= AROUND_A_PAGE;
        let others: Vec<_> = self.packages.keys().filter(|id| *id != skill).collect();
        if !others.is_empty() {
            let named = format!(
                "Read `SKILL.md` of these too (`--skill <id>`, or `skill`): {}.\n",
                names(&others)
            );
            let counted = format!(
                "Read `SKILL.md` of {} more skills: see `skills.report`.\n",
                others.len()
            );
            lines += match others.len() <= MOST_NAMES && fits(&format!("{lines}{named}")) {
                true => &named,
                false => &counted,
            };
        }
        let mut more = false;
        for gap in gaps {
            // What is lacking comes first, and what to do about it after a colon.
            let short = gap.split_once(": ").map_or(gap.as_str(), |(what, _)| what);
            let line = [gap, short].map(|gap| format!("It {gap}.\n"));
            let line = line.iter().find(|line| fits(&format!("{lines}{line}")));
            more |= line.is_none_or(|line| !line.contains(gap));
            lines += line.map_or("", String::as_str);
        }
        if more {
            lines += MORE_GAPS;
        }
        let mut packages = self.packages.values();
        let run = "Run its tools with `skills run <use> <tool>`, or `skills.run`. One that changes \
                   something needs `run-change`, or `skills.run_change`.\n";
        // The commands' own help and descriptions say it too.
        if packages.any(|package| !package.manifest().tools.is_empty())
            && fits(&format!("{lines}{run}"))
        {
            lines += run;
        }
        lines
    }

    fn save(&self, folder: &Path) -> Result<(), OperationError> {
        let number = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
        let sent = self.pages.iter().map(|page| Sent {
            skill: page.skill.to_string(),
            path: page.path.clone(),
            tokens: number(page.tokens),
        });
        let called = self.called.iter().map(|called| Called {
            skill: called.skill.to_string(),
            tool: called.tool.clone(),
            version: called.version,
            calls: number(called.calls),
            tokens: number(called.tokens),
        });
        let changes = self.changes.iter();
        let content = Content {
            format_version: FORMAT_VERSION,
            skill: self.skill.to_string(),
            skills: serde_json::from_str(&self.lock.to_text()).expect("our own JSON"),
            changes: changes
                .map(|(id, own)| (id.to_string(), own.source().into()))
                .collect(),
            sent: sent.collect(),
            called: called.collect(),
            last_command: now(),
        };
        let text = serde_json::to_string_pretty(&content).expect("plain values serialize") + "\n";
        if text.len() > MOST_BYTES {
            return Err(refused(
                "use_too_large",
                "the project's own changes to these skills are too long for one use: shorten them",
            ));
        }
        let file = folder.join(file_name(self.id));
        files::replace(files::new_name(folder), &file, text.as_bytes())
            .map_err(|err| failed("this use couldn't be saved, so nothing was sent", &err))
    }
}
