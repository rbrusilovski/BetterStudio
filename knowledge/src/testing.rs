//! Made-up sources for tests: a small creator docs, a community repository and a download that
//! never touches the network. Nothing here is Roblox's: every class, page and value is invented.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use betterstudio_protocol::digest::sha256_hex;
use flate2::Compression;
use flate2::write::GzEncoder;
use tar::EntryType;

use crate::download::Download;
use crate::error::{Error, ErrorKind, Result};
use crate::fetch::{Fetched, fetch};
use crate::place::Place;
use crate::sources::{Sources, files_digest};

/// A made-up reference file that has the awkward cases: a member with parameters, two with one
/// name, a property that looks open but isn't, and deprecation in either place.
pub const WIDGET: &str = "\
name: Widget
type: class
memory_category: Gadgets
summary: |
  A made-up thing that whirs quietly in the corner of an invented workshop.
description: |
  Widgets whir. This sentence exists only so that a test can plant it somewhere and find it again.

  ```lua
  local widget = Workshop.new('Widget')
  ```
code_samples: []
inherits:
  - Gizmo
tags: []
deprecation_message: ''
properties:
  - name: Widget.Blueprint
    summary: |
      The plan the widget was made from.
    description: |
      The plan.
    type: PlanString
    tags:
      - Hidden
    deprecation_message: ''
    security:
      read: None
      write: WorkshopSecurity
    capabilities:
      - ForemanOnly
  - name: Widget.Speed
    summary: |
      How fast it whirs.
    description: ''
    type: float
    tags: []
    deprecation_message: |
      Use `Widget.Pace` instead.
    security:
      read: None
      write: None
    capabilities: []
methods:
  - name: Widget:Assemble
    summary: |
      Puts the widget together.
    description: ''
    parameters:
      - name: spindle
        type: Spindle
        default:
        summary: |
          The spindle to turn.
      - name: turns
        type: int
        default: 12
        summary: |
          How often to turn it.
    returns:
      - type: AssemblyResult
        summary: |
          How it went.
    tags:
      - Deprecated
    deprecation_message: ''
    security: None
events:
  - name: Widget.Speed
    summary: |
      Fires when it changes speed.
    description: ''
    parameters: []
    tags: []
    deprecation_message: ''
    security: None
";

/// A made-up enum.
pub const FINISH: &str = "\
name: Finish
type: enum
summary: |
  How a widget is painted.
description: ''
code_samples: []
tags: []
deprecation_message: ''
items:
  - name: Matte
    summary: |
      Not shiny.
    value: 0
    tags: []
    deprecation_message: ''
  - name: Glossy
    summary: |
      Shiny.
    value: 17
    tags: []
    deprecation_message: ''
";

/// A made-up page with a code sample.
pub const PAGE: &str = "\
---
title: Whirring
description: How widgets whir.
---

Widgets whir when their spindle turns, which only the workshop may do while nobody is looking.

```lua
widget:Assemble(spindle, 3)
print('whirring along happily in the invented workshop example')
return widget
```
";

/// A made-up community page that cites a refused source once.
pub const SKILL: &str = "\
---
name: widget-care
sources:
  - https://devforum.roblox.com/t/made-up/1
---

# Widget care

- Oil the spindle twice a year, whatever the workshop tells you about it.
- A forum post swears by butter ([thread](https://devforum.roblox.com/t/made-up/2)),
  which is a claim nobody here has tested.
- Never lend a widget to a stranger.
";

const LICENSE_A: &str = "Made-up license A. Do what you like.\n";
const README: &str = "# Docs\n\nThe text is free for\neveryone to use.\n";

/// Made-up sources and what their addresses answer.
pub struct World {
    /// The pins, as `sources.json` would hold them.
    pub sources: Sources,
    files: BTreeMap<(String, String), String>,
    /// What each address answers. Change one to change what is on the made-up internet.
    pub answers: BTreeMap<String, Vec<u8>>,
    /// Every address asked for.
    pub asked: Mutex<Vec<String>>,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    /// A small creator docs and a community repository.
    pub fn new() -> Self {
        let license = sha256_hex(LICENSE_A.as_bytes());
        let sources = format!(
            r#"{{"format": 1, "repositories": [
              {{"id": "docs", "name": "Example/docs", "branch": "main",
                "commit": "{c1}", "commit_date": "2026-01-02T03:04:05Z", "files_sha256": "{zero}",
                "kind": "creator_docs", "folders": ["content/en-us/"],
                "skip": ["content/en-us/private/"], "copyright": ["2026 Example"],
                "licenses": [{{"path": "LICENSE", "sha256": "{license}"}}],
                "sentences": [{{"path": "README.md", "text": "The text is free for everyone to use."}}]}},
              {{"id": "skills", "name": "Example/skills", "branch": "main",
                "commit": "{c2}", "commit_date": "2026-01-03T03:04:05Z", "files_sha256": "{zero}",
                "kind": "community_skills", "row": "12", "folders": ["skills/"],
                "copyright": ["2026 Somebody"],
                "licenses": [{{"path": "LICENSE", "sha256": "{license}"}}]}}
            ]}}"#,
            c1 = "1".repeat(40),
            c2 = "2".repeat(40),
            zero = "0".repeat(64),
        );
        let mut world = Self {
            sources: Sources::parse(&sources).expect("the made-up sources are valid"),
            files: BTreeMap::new(),
            answers: BTreeMap::new(),
            asked: Mutex::new(Vec::new()),
        };
        let engine = "content/en-us/reference/engine";
        for (repo, path, text) in [
            ("docs", "LICENSE", LICENSE_A),
            ("docs", "README.md", README),
            ("docs", "content/en-us/whirring.md", PAGE),
            ("docs", "content/en-us/private/secret.md", "not accepted\n"),
            ("docs", "content/en-us/picture.png", "not accepted\n"),
            ("skills", "LICENSE", LICENSE_A),
            ("skills", "skills/care/SKILL.md", SKILL),
            ("skills", "skills/care/tests/test.md", "not accepted\n"),
            ("skills", "other/notes.md", "not accepted\n"),
        ] {
            world.put(repo, path, text);
        }
        world.put(
            "docs",
            &format!("{engine}/STUDIO_VERSION"),
            "0.1.2.3\nversion-0\n",
        );
        world.put("docs", &format!("{engine}/classes/Widget.yaml"), WIDGET);
        world.put("docs", &format!("{engine}/enums/Finish.yaml"), FINISH);
        world.publish();
        world
    }

    /// Changes one file. [`World::publish`] makes it what the internet has.
    pub fn put(&mut self, repo: &str, path: &str, text: &str) {
        self.files.insert((repo.into(), path.into()), text.into());
    }

    /// Puts every file on the made-up internet and pins it.
    pub fn publish(&mut self) {
        self.publish_without_pinning();
        for repo in &mut self.sources.repositories {
            let taken: Vec<(&str, &[u8])> = self
                .files
                .iter()
                .filter(|((id, path), _)| *id == repo.id && repo.takes(path))
                .map(|((_, path), text)| (path.as_str(), text.as_bytes()))
                .collect();
            repo.files_sha256 = files_digest(taken);
        }
    }

    /// Puts every file on the made-up internet, but leaves the pins as they were.
    pub fn publish_without_pinning(&mut self) {
        for repo in &self.sources.repositories {
            let files: Vec<(&str, &str)> = self
                .files
                .iter()
                .filter(|((id, _), _)| *id == repo.id)
                .map(|((_, path), text)| (path.as_str(), text.as_str()))
                .collect();
            for (path, text) in &files {
                let url = repo.current_url(path);
                self.answers.insert(url, text.as_bytes().to_vec());
            }
            let name = repo.name.split('/').next_back().unwrap_or_default();
            let archive = tar_gz(&format!("{name}-{}", repo.commit), &files);
            self.answers.insert(repo.archive_url(), archive);
        }
    }

    /// Fetches into `place`.
    pub fn fetch(&self, place: &Place) -> Result<Fetched> {
        fetch(place, &self.sources, self, &mut |_| {})
    }
}

impl Download for World {
    fn get(&self, url: &str, to: &Path) -> Result<()> {
        self.asked.lock().unwrap().push(url.into());
        let answer = self
            .answers
            .get(url)
            .ok_or_else(|| Error::new(ErrorKind::Download, format!("nothing at {url}")))?;
        fs::write(to, answer).map_err(|err| Error::io("save a download", &err))
    }
}

/// A `.tar.gz` with `files` in one folder, as GitHub makes them.
pub fn tar_gz(folder: &str, files: &[(&str, &str)]) -> Vec<u8> {
    let names: Vec<String> = files.iter().map(|(n, _)| format!("{folder}/{n}")).collect();
    let entries: Vec<(&str, EntryType, &str)> = names
        .iter()
        .zip(files)
        .map(|(name, (_, text))| (name.as_str(), EntryType::Regular, *text))
        .collect();
    gzip(&tar_with(&entries))
}

/// A tar with exactly these names and entry types, also ones no honest tool would write.
pub fn tar_with(entries: &[(&str, EntryType, &str)]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, kind, text) in entries {
        let mut header = tar::Header::new_ustar();
        header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(*kind);
        header.set_mode(0o644);
        header.set_size(text.len() as u64);
        header.set_cksum();
        tar.append(&header, text.as_bytes()).unwrap();
    }
    tar.into_inner().unwrap()
}

/// `bytes` as gzip.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(bytes).unwrap();
    gz.finish().unwrap()
}
