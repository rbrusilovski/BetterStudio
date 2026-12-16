//! `studio.read`: read one instance's properties, record its baseline and give it a revision
//! (decision 0007 rules 8, 9 and 12).
//!
//! A read is two calls: `inspect_instance` for the instance, then `search_game_tree` under its
//! parent to confirm the path names exactly one instance (dot paths repeat when names repeat).
//! A path that names more than one is refused as ambiguous.

use betterstudio_protocol::{OperationError, ResourceId, ResourceKind, ResourceRef, Revision};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::contract::Feature;
use crate::errors::{self, ReplyContext, ReplyKind};
use crate::revisions::InstanceKey;
use crate::tools::StudioTool;

/// What `studio.read` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    /// The Studio to read from, from `studio.probe`. Never chosen for the agent (§13.1).
    pub studio_id: String,
    /// The instance's dot path, such as `Workspace.FixtureLab.RoundTrip`.
    pub path: String,
    /// The properties to return; all of them when absent. Every one must exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<Vec<String>>,
}

/// What `studio.read` returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ReadOutput {
    /// The Studio read from.
    pub studio_id: String,
    /// The instance's path, as Studio spelled it.
    pub path: String,
    /// The instance's class.
    pub class_name: String,
    /// The instance's `uniqueId`, when Studio gave one. Without it the instance can be read but
    /// not written (0007 rule 8).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    /// The requested properties (all of them by default), as Studio reported them.
    pub properties: Map<String, Value>,
    /// The instance's revision after this read (0007 rule 9).
    pub revision: Revision,
    /// Whether this run had read it before and found other values this time.
    pub changed_since_last_read: bool,
    /// The instance as a resource: kind `studio_instance`.
    pub resource: ResourceRef,
}

/// The instance resource for `key` in `studio_id` (0007 rule 8).
pub fn instance_resource(
    studio_id: &str,
    key: &InstanceKey,
) -> Result<ResourceRef, OperationError> {
    let id = match key {
        InstanceKey::UniqueId(uid) => format!("{studio_id}:{uid}"),
        InstanceKey::PathClass { path, .. } => format!("{studio_id}:path={path}"),
    };
    Ok(ResourceRef {
        kind: ResourceKind::parse("studio_instance").expect("a valid kind"),
        id: ResourceId::parse(id).map_err(|e| {
            errors::invalid_input(format!("The studio_id or path can't name a resource: {e}."))
        })?,
    })
}

/// One instance as `inspect_instance` describes it.
pub(crate) struct Inspected {
    pub(crate) path: String,
    pub(crate) class: String,
    pub(crate) unique_id: Option<String>,
    pub(crate) properties: Map<String, Value>,
}

fn parse_instance(v: &Value, requested_path: &str) -> Option<Inspected> {
    let o = v.as_object()?;
    Some(Inspected {
        path: o
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or(requested_path)
            .to_string(),
        class: o.get("className")?.as_str()?.to_string(),
        unique_id: o
            .get("uniqueId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        properties: o.get("properties")?.as_object()?.clone(),
    })
}

/// Reads `inspect_instance`'s answer for `path`: one instance, or, when the path names several,
/// Studio's `{"note", "count", "totalFound", "matches": [...]}` (macOS run 1), which is refused
/// as ambiguous with every match's path, class and `uniqueId` (0007 rule 8). Anything else is
/// `capability_unavailable` with the text attached.
pub(crate) fn parse_inspect(
    text: &str,
    studio_id: &str,
    path: &str,
) -> Result<Inspected, OperationError> {
    let unexpected = || {
        errors::unexpected_reply(
            StudioTool::InspectInstance,
            &crate::ToolReply {
                is_error: false,
                text: text.to_string(),
            },
            "an instance",
        )
    };
    let parsed: Value = serde_json::from_str(text).map_err(|_| unexpected())?;
    let items = match &parsed {
        Value::Object(o) if o.contains_key("matches") => o
            .get("matches")
            .and_then(Value::as_array)
            .ok_or_else(unexpected)?,
        // Not seen from Studio; kept because the tool's description allows a plain list.
        Value::Array(items) => items,
        Value::Object(_) => return parse_instance(&parsed, path).ok_or_else(unexpected),
        _ => return Err(unexpected()),
    };
    match items.len() {
        0 => Err(unexpected()),
        1 => parse_instance(&items[0], path).ok_or_else(unexpected),
        _ => {
            let matches = items
                .iter()
                .map(|i| {
                    json!({
                        "path": i.get("path"),
                        "class_name": i.get("className"),
                        "unique_id": i.get("uniqueId"),
                    })
                })
                .collect();
            let ids = items
                .iter()
                .filter_map(|i| i.get("uniqueId").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            Err(errors::ambiguous_path(studio_id, path, matches, ids))
        }
    }
}

fn inspect_args(studio_id: &str, path: &str) -> Map<String, Value> {
    Map::from_iter([
        ("studio_id".to_string(), json!(studio_id)),
        ("path".to_string(), json!(path)),
    ])
}

/// Refuses input that can't be sent: empty, too long, or holding control characters.
pub(crate) fn check_text(field: &str, value: &str, max: usize) -> Result<(), OperationError> {
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(errors::invalid_input(format!(
            "{field} must be 1 to {max} bytes with no control characters."
        )));
    }
    Ok(())
}

impl StudioAdapter {
    /// Reads one instance (`studio.read`).
    pub async fn read(&self, request: &ReadRequest) -> Result<ReadOutput, OperationError> {
        check_text("studio_id", &request.studio_id, 256)?;
        check_text("path", &request.path, 1024)?;
        for p in request.properties.iter().flatten() {
            check_text("Each property name", p, 256)?;
        }
        let studio_id = request.studio_id.as_str();

        let contract = self
            .connection()
            .contract()
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        if !contract.allows(Feature::Read) {
            return Err(errors::feature_off(Feature::Read, &contract));
        }

        let instance = self.inspect(studio_id, &request.path).await?;
        self.confirm_unique(studio_id, &instance).await?;

        let properties = match &request.properties {
            None => instance.properties.clone(),
            Some(names) => {
                let mut out = Map::new();
                for name in names {
                    let value = instance
                        .properties
                        .get(name)
                        .ok_or_else(|| errors::missing_property(&instance.path, name))?;
                    out.insert(name.clone(), value.clone());
                }
                out
            }
        };

        let key = match &instance.unique_id {
            Some(uid) => InstanceKey::UniqueId(uid.clone()),
            None => InstanceKey::PathClass {
                path: instance.path.clone(),
                class: instance.class.clone(),
            },
        };
        let resource = instance_resource(studio_id, &key)?;
        let observed = self.revisions().observe(
            studio_id,
            key,
            &instance.path,
            &instance.class,
            instance.properties,
        );
        Ok(ReadOutput {
            studio_id: studio_id.to_string(),
            path: instance.path,
            class_name: instance.class,
            unique_id: instance.unique_id,
            properties,
            revision: observed.revision,
            changed_since_last_read: observed.changed_since_last_read,
            resource,
        })
    }

    /// Calls a read tool and maps its errors, dropping the Studio's baselines when the server
    /// says it isn't connected (0007 rule 6).
    pub(crate) async fn read_call(
        &self,
        tool: StudioTool,
        studio_id: &str,
        path: &str,
        args: Map<String, Value>,
    ) -> Result<String, OperationError> {
        let reply = self
            .connection()
            .call(tool, args)
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        self.reply_text(tool, studio_id, path, reply)
    }

    /// A read tool's reply as text, or the error it stands for, dropping the Studio's baselines
    /// when the server says it isn't connected (0007 rule 6).
    pub(crate) fn reply_text(
        &self,
        tool: StudioTool,
        studio_id: &str,
        path: &str,
        reply: crate::ToolReply,
    ) -> Result<String, OperationError> {
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: Some(path),
        };
        if let Some(e) = errors::from_reply(tool, &reply, cx) {
            if matches!(
                errors::reply_kind(&reply),
                ReplyKind::StudioIdNotConnected | ReplyKind::PlaceNotOpen
            ) {
                self.revisions().drop_studio(studio_id);
            }
            return Err(e);
        }
        Ok(reply.text)
    }

    pub(crate) async fn inspect(
        &self,
        studio_id: &str,
        path: &str,
    ) -> Result<Inspected, OperationError> {
        let tool = StudioTool::InspectInstance;
        let text = self
            .read_call(tool, studio_id, path, inspect_args(studio_id, path))
            .await?;
        parse_inspect(&text, studio_id, path)
    }

    /// [`Self::inspect`], with "nothing at that path" as `None` instead of an error.
    pub(crate) async fn inspect_if_present(
        &self,
        studio_id: &str,
        path: &str,
    ) -> Result<Option<Inspected>, OperationError> {
        let tool = StudioTool::InspectInstance;
        let reply = self
            .connection()
            .call(tool, inspect_args(studio_id, path))
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        if errors::reply_kind(&reply) == ReplyKind::InstanceNotFound {
            return Ok(None);
        }
        let text = self.reply_text(tool, studio_id, path, reply)?;
        parse_inspect(&text, studio_id, path).map(Some)
    }

    /// Confirms with `search_game_tree` that the instance's path names exactly one instance
    /// under its parent. Top-level paths (services) aren't checked (0007 rule 8).
    pub(crate) async fn confirm_unique(
        &self,
        studio_id: &str,
        instance: &Inspected,
    ) -> Result<(), OperationError> {
        let Some((parent, name)) = instance.path.rsplit_once('.') else {
            return Ok(());
        };
        let tool = StudioTool::SearchGameTree;
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("path".to_string(), json!(parent)),
            ("max_depth".to_string(), json!(1)),
            ("keywords".to_string(), json!(name)),
        ]);
        let text = self
            .read_call(tool, studio_id, &instance.path, args)
            .await?;
        let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&text) else {
            return Err(errors::unexpected_reply(
                tool,
                &crate::ToolReply {
                    is_error: false,
                    text,
                },
                "a list of instances",
            ));
        };
        let matches: Vec<Value> = entries
            .iter()
            .filter(|e| e.get("fullPath").and_then(Value::as_str) == Some(instance.path.as_str()))
            .map(|e| json!({ "path": e.get("fullPath"), "class_name": e.get("className") }))
            .collect();
        match matches.len() {
            1 => Ok(()),
            0 => Err(errors::unconfirmed_path(studio_id, &instance.path)),
            _ => Err(errors::ambiguous_path(
                studio_id,
                &instance.path,
                matches,
                instance.unique_id.iter().cloned().collect(),
            )),
        }
    }
}
