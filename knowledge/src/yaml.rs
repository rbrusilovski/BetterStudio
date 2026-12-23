//! YAML as plain text values. The engine reference is looked up exactly as Roblox wrote it, so a
//! scalar keeps its spelling: only an empty unquoted one is nothing. Anchors, tags, repeated keys
//! and deep nesting are refused: none of our sources use them, so one is a sign of a damaged or
//! crafted file.

use std::collections::BTreeMap;

use serde::Serialize;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};
use yaml_rust2::scanner::{Marker, TScalarStyle};

/// How deep a file may nest. The engine reference goes to 5.
const MAX_DEPTH: usize = 32;

/// One YAML value. Map keys are sorted, so the same file always serializes to the same text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Node {
    /// Written with nothing after the colon.
    Nothing,
    /// Any other scalar, as written.
    Text(String),
    /// A sequence.
    List(Vec<Node>),
    /// A mapping.
    Map(BTreeMap<String, Node>),
}

impl Node {
    /// The value as text, when it is a scalar with something in it.
    pub fn text(&self) -> Option<&str> {
        match self {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// Parses one document. The error names the line, never the text.
pub fn parse(text: &str) -> Result<Node, String> {
    let mut builder = Builder::default();
    Parser::new_from_str(text)
        .load(&mut builder, true)
        .map_err(|err| format!("line {}: not valid YAML", err.marker().line()))?;
    if let Some(problem) = builder.problem {
        return Err(problem);
    }
    match (builder.documents, builder.root) {
        (0 | 1, root) => Ok(root.unwrap_or(Node::Nothing)),
        _ => Err("more than one YAML document".into()),
    }
}

/// A list or map still being read.
enum Open {
    List(Vec<Node>),
    Map(BTreeMap<String, Node>, Option<String>),
}

#[derive(Default)]
struct Builder {
    stack: Vec<Open>,
    root: Option<Node>,
    documents: usize,
    problem: Option<String>,
}

impl Builder {
    fn add(&mut self, node: Node) -> Result<(), &'static str> {
        match self.stack.last_mut() {
            None => self.root = Some(node),
            Some(Open::List(items)) => items.push(node),
            Some(Open::Map(map, key)) => match key.take() {
                None => match node {
                    Node::Text(text) => *key = Some(text),
                    _ => return Err("a key that isn't text"),
                },
                Some(name) => {
                    if map.insert(name, node).is_some() {
                        return Err("the same key twice");
                    }
                }
            },
        }
        Ok(())
    }

    fn event(&mut self, event: Event) -> Result<(), &'static str> {
        match event {
            Event::DocumentStart => self.documents += 1,
            Event::Alias(_) => return Err("an alias"),
            Event::Scalar(_, _, anchor, tag) if anchor != 0 || tag.is_some() => {
                return Err("an anchor or a tag");
            }
            Event::Scalar(text, TScalarStyle::Plain, _, _) if text.is_empty() || text == "~" => {
                self.add(Node::Nothing)?;
            }
            Event::Scalar(text, ..) => self.add(Node::Text(text))?,
            Event::SequenceStart(anchor, tag) | Event::MappingStart(anchor, tag)
                if anchor != 0 || tag.is_some() =>
            {
                return Err("an anchor or a tag");
            }
            Event::SequenceStart(..) => self.open(Open::List(Vec::new()))?,
            Event::MappingStart(..) => self.open(Open::Map(BTreeMap::new(), None))?,
            Event::SequenceEnd | Event::MappingEnd => {
                let done = match self.stack.pop() {
                    Some(Open::List(items)) => Node::List(items),
                    Some(Open::Map(map, None)) => Node::Map(map),
                    _ => return Err("a map that ends early"),
                };
                self.add(done)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn open(&mut self, open: Open) -> Result<(), &'static str> {
        if self.stack.len() >= MAX_DEPTH {
            return Err("nesting that is too deep");
        }
        self.stack.push(open);
        Ok(())
    }
}

impl MarkedEventReceiver for Builder {
    fn on_event(&mut self, event: Event, mark: Marker) {
        if self.problem.is_none()
            && let Err(what) = self.event(event)
        {
            self.problem = Some(format!("line {}: {what}", mark.line()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> String {
        serde_json::to_string(&parse(text).unwrap()).unwrap()
    }

    #[test]
    fn values_keep_their_spelling() {
        assert_eq!(
            json("b: true\na: 0.10\nc:\nd: ''\ne: null\nf: |\n  one\n  two\ng: [x, 'y']\n"),
            r#"{"a":"0.10","b":"true","c":null,"d":"","e":"null","f":"one\ntwo\n","g":["x","y"]}"#
        );
    }

    #[test]
    fn what_our_sources_never_use_is_refused() {
        for (text, what) in [
            ("a: &x 1\nb: *x\n", "anchor"),
            ("a: !!str 1\n", "tag"),
            ("a: 1\na: 2\n", "twice"),
            ("? [a]\n: 1\n", "key"),
            ("a: 1\n---\nb: 2\n", "more than one"),
            ("a: [1\n", "line"),
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains(what), "{text:?}: {err}");
        }
        let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
        assert!(parse(&deep).unwrap_err().contains("deep"));
    }
}
