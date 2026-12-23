//! `licenses.json`: the outside sources and what we owe them.

use std::collections::BTreeSet;

use crate::LICENSES_FILE;
use crate::finding::{Findings, Refused};
use crate::forms::SkillId;
use crate::manifest::{Manifest, PartKind, part_path, skill_id};
use crate::tree::{Document, Places, Reader, Table};

// These two must never go down (see `crate::MOST_FILES`).
const MOST_LINK_CHARS: usize = 300;
const MOST_LICENSE_CHARS: usize = 64;

/// One outside source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its ID, which parts name.
    pub id: SkillId,
    /// Its title.
    pub title: String,
    /// Where it is, starting with `https://`.
    pub link: String,
    /// The SPDX name of its license.
    pub license: String,
    /// The line we owe.
    pub credit: String,
    /// The part with the license's full text, when that is owed.
    pub notice: Option<String>,
}

/// Reads `licenses.json` and checks it against the parts. The places come along for what is said
/// about a field later.
pub(crate) fn read(text: &str, manifest: &Manifest) -> Result<(Vec<Source>, Places), Refused> {
    let mut found = Findings::default();
    let (reader, mut top) = Document::from_json(LICENSES_FILE, text)?.open(&mut found)?;
    let list = top.take(&reader, "sources", &mut found);
    let list = list.and_then(|item| reader.list(item, &mut found));
    top.finish(&reader, &mut found);

    let mut sources = Vec::new();
    let mut seen = BTreeSet::new();
    for item in list.unwrap_or_default() {
        let field = item.field.clone();
        let Some(mut table) = reader.table(item, &mut found) else {
            continue;
        };
        let read = source(&reader, &mut table, &mut found);
        table.finish(&reader, &mut found);
        if let Some(source) = read {
            let id = format!("{field}.id");
            reader.once(&id, &source.id, &mut seen, &mut found);
            agree(&reader, &field, &source, manifest, &mut found);
            sources.push(source);
        }
    }
    found.done()?;
    Ok((sources, reader.into_places()))
}

fn source(r: &Reader, table: &mut Table, f: &mut Findings) -> Option<Source> {
    let id = table.take(r, "id", f).and_then(|i| skill_id(r, i, f));
    let title = table.take(r, "title", f).and_then(|i| r.line(i, f));
    let link = table.take(r, "link", f).and_then(|item| {
        let field = item.field.clone();
        let link = r.line(item, f)?;
        let ok = link.len() <= MOST_LINK_CHARS
            && link.len() > "https://".len()
            && link.starts_with("https://")
            && link.bytes().all(|b| b.is_ascii_graphic());
        if !ok {
            let message = format!(
                "must start with `https://` and be at most {MOST_LINK_CHARS} printable ASCII \
                 characters without spaces"
            );
            r.refuse(&field, message, f);
        }
        ok.then_some(link)
    });
    let license = table.take(r, "license", f).and_then(|item| {
        let form = format!("one SPDX name: 1 to {MOST_LICENSE_CHARS} of `A-Z a-z 0-9 . - +`");
        let parse = |text: &str| {
            let ok = (1..=MOST_LICENSE_CHARS).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b));
            ok.then(|| text.to_owned())
        };
        r.formed(item, &form, parse, f)
    });
    let credit = table.take(r, "credit", f).and_then(|i| r.line(i, f));
    let notice = match table.take_optional(r, "notice") {
        None => Some(None),
        Some(item) => part_path(r, item, f).map(Some),
    };
    Some(Source {
        id: id?,
        title: title?,
        link: link?,
        license: license?,
        credit: credit?,
        notice: notice?,
    })
}

fn agree(r: &Reader, field: &str, source: &Source, m: &Manifest, f: &mut Findings) {
    if !m.parts.iter().any(|part| part.sources.contains(&source.id)) {
        r.refuse(&format!("{field}.id"), "is a source no part names", f);
    }
    if let Some(notice) = &source.notice {
        let is_notice = |kind| kind == PartKind::Notice;
        if !(m.parts.iter()).any(|part| part.path == *notice && is_notice(part.kind)) {
            let message = "must be the path of a part whose kind is `notice`";
            r.refuse(&format!("{field}.notice"), message, f);
        }
    }
}
