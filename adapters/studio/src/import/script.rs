//! The import's Luau templates and the calls they make. What goes into one is a JSON document and
//! base64 made here: no name or text from a file or an agent becomes Luau code.

use betterstudio_protocol::OperationError;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::plan::{Node, Picture, Shape};
use crate::StudioAdapter;
use crate::errors::{self, ReplyContext};
use crate::luau::long_bracket;
use crate::tools::StudioTool;
use crate::write::maybe_sent;

const COMMON: &str = include_str!("../../luau/import_common.luau");
const PARAMS: &str = "__BETTERSTUDIO_PARAMS__";
const DATA: &str = "__BETTERSTUDIO_DATA__";

/// One template: its first line, which says what it is to a person reading Studio's log, and its
/// body, which follows the part all of them share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Template {
    /// Makes things in Studio's memory. May wait.
    Prepare,
    /// Puts the model in the place. Never waits.
    Add,
    /// Looks. May wait.
    Read,
    /// Looks for what a person imported by hand. May wait.
    Arrived,
}

impl Template {
    fn name(self) -> &'static str {
        match self {
            Template::Prepare => "import_prepare/1",
            Template::Add => "import_add/1",
            Template::Read => "import_read/1",
            Template::Arrived => "import_arrived/1",
        }
    }

    pub(crate) fn body(self) -> &'static str {
        match self {
            Template::Prepare => include_str!("../../luau/import_prepare.luau"),
            Template::Add => include_str!("../../luau/import_add.luau"),
            Template::Read => include_str!("../../luau/import_read.luau"),
            Template::Arrived => include_str!("../../luau/import_arrived.luau"),
        }
    }

    /// The template with its parameters and data.
    pub(crate) fn fill(self, mut params: Value, data: &str) -> String {
        let name = self.name();
        params["template"] = json!(name);
        // The common part is filled before the rest is put behind it, and the data goes in last,
        // so nothing in the parameters can be taken for a placeholder.
        let (before, after) = COMMON.split_once(PARAMS).expect("it has parameters");
        let (between, after) = after.split_once(DATA).expect("it has data");
        [
            &format!("-- betterstudio:{name} (decision 0018)\nlocal TEMPLATE = \"{name}\"\n"),
            before,
            &long_bracket(&params.to_string()),
            between,
            &long_bracket(data),
            after,
            self.body(),
        ]
        .concat()
    }
}

/// Why a call gave no answer to go on.
#[derive(Debug)]
pub(crate) enum Stopped {
    /// It didn't run, or it refused and changed nothing.
    Before(OperationError),
    /// Studio's server says that this Studio isn't connected. The call most likely never reached it,
    /// but only a look at the place can say so.
    Gone(OperationError),
    /// Nobody can say whether it ran.
    Unsure(OperationError),
}

impl Stopped {
    pub(crate) fn error(self) -> OperationError {
        match self {
            Stopped::Before(error) | Stopped::Gone(error) | Stopped::Unsure(error) => error,
        }
    }
}

/// A template's refusal, or why a step of a prepare call failed.
#[derive(Debug, Deserialize)]
struct Refused {
    reason: String,
    detail: Option<String>,
}

impl StudioAdapter {
    /// Runs one template and gives its answer.
    pub(crate) async fn import_call(
        &self,
        studio_id: &str,
        name: &str,
        template: Template,
        params: Value,
        data: &str,
    ) -> Result<Value, Stopped> {
        let tool = StudioTool::ExecuteLuau;
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("code".to_string(), json!(template.fill(params, data))),
        ]);
        // On the heap: an import nests many calls, and their state would fill the thread's stack.
        let answer = match Box::pin(self.connection().call(tool, args)).await {
            Ok(answer) => answer,
            Err(e) => {
                let error = errors::from_call_error(&e);
                return Err(if maybe_sent(tool, &e) {
                    Stopped::Unsure(error)
                } else {
                    Stopped::Before(error)
                });
            }
        };
        let reply = &answer.reply;
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: None,
        };
        if let Some(error) = errors::from_reply(tool, reply, cx) {
            self.drop_if_gone(&answer, studio_id);
            return Err(if errors::studio_gone(errors::reply_kind(reply)) {
                Stopped::Gone(error)
            } else {
                Stopped::Unsure(error)
            });
        }
        let parsed: Option<Value> = serde_json::from_str(&reply.text).ok();
        let Some(answer) = parsed.filter(|v| v["template"] == json!(template.name())) else {
            return Err(Stopped::Unsure(errors::unexpected_reply(
                tool,
                reply,
                "the import template's answer",
            )));
        };
        if let Ok(refused) = Refused::deserialize(&answer["refused"]) {
            let detail = refused.detail.as_deref();
            let error = errors::import_refused(studio_id, name, &refused.reason, detail);
            return Err(Stopped::Before(error));
        }
        Ok(answer)
    }
}

/// A shape, a picture or a part, for a message that says what couldn't be made.
pub(crate) fn failed_at(answer: &Value) -> Option<(usize, &str)> {
    let failed = answer.get("failed")?;
    let at = failed["at"].as_u64().unwrap_or(0) as usize;
    Some((at, failed["error"].as_str().unwrap_or("no reason given")))
}

/// How many items from the start of `sizes` go in one call: as many as fit in `most` bytes, and at
/// least one.
pub(crate) fn fitting(sizes: impl Iterator<Item = usize>, most: usize, count: usize) -> usize {
    let mut total = 0;
    let fits = sizes
        .take(count)
        .take_while(|size| {
            total += size;
            total <= most
        })
        .count();
    fits.max(1)
}

pub(crate) fn shapes_data(shapes: &[Shape]) -> String {
    base64(shapes.iter().flat_map(|s| &s.data))
}

pub(crate) fn pictures_data(pictures: &[Picture]) -> String {
    base64(pictures.iter().flat_map(|p| &p.rgba))
}

/// A node as `import_prepare.luau` takes it.
pub(crate) fn node(node: &Node) -> Value {
    let mut out = json!({
        "name": node.name,
        "parent": node.parent,
        "pivot": node.pivot.components(),
    });
    if let Some(part) = &node.part {
        let mut maps = Map::new();
        for (map, picture) in part.maps.named() {
            if let Some(picture) = picture {
                maps.insert(map.into(), json!(picture));
            }
        }
        out["part"] = json!({
            "shape": part.shape,
            "frame": part.frame.components(),
            "offset": part.offset,
            "color": part.color,
            "transparency": part.transparency,
            "double_sided": part.double_sided,
            "maps": maps,
        });
    }
    out
}

/// Standard base64, with padding.
fn base64<'a>(bytes: impl Iterator<Item = &'a u8>) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = bytes.copied();
    let mut out = String::with_capacity(bytes.size_hint().0 / 3 * 4 + 4);
    while let Some(a) = bytes.next() {
        let (b, c) = (bytes.next(), bytes.next());
        let n = u32::from_be_bytes([0, a, b.unwrap_or(0), c.unwrap_or(0)]);
        let letter = |shift: u32| char::from(LETTERS[(n >> shift & 63) as usize]);
        out.push(letter(18));
        out.push(letter(12));
        out.push(if b.is_some() { letter(6) } else { '=' });
        out.push(if c.is_some() { letter(0) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_one() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes().iter()), coded);
        }
        assert_eq!(base64([0xfb, 0xff, 0xfe].iter()), "+//+");
    }

    #[test]
    fn calls_are_filled_to_the_limit_and_never_empty() {
        let fit = |sizes: &[usize], most, count| fitting(sizes.iter().copied(), most, count);
        assert_eq!(fit(&[4, 4, 4], 8, 10), 2);
        assert_eq!(fit(&[9, 1], 8, 10), 1, "one that is too big goes alone");
        assert_eq!(fit(&[1, 1, 1], 8, 2), 2);
    }

    /// Names from a file are data: nothing in one closes the string it is in.
    #[test]
    fn a_name_never_becomes_code() {
        let nasty = "]]]==] error('no') __BETTERSTUDIO_DATA__ __BETTERSTUDIO_PARAMS__ [==[";
        let code = Template::Add.fill(json!({ "name": nasty }), "QUJD");
        let params = json!({ "name": nasty, "template": "import_add/1" }).to_string();
        assert!(code.contains(&format!("local PARAMS = [===[{params}]===]\n")));
        assert!(code.contains("local DATA = [=[QUJD]=]\n"));
    }
}
