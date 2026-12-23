//! `rig.inspect`'s Studio side: reads what can make an instance of the open place a rig (roadmap
//! 2A). `betterstudio_toolkit::rig` says what that makes of it, which [`RigRead::judge`] asks: apart
//! from the reading, so that it takes no part of a Studio's turn.
//!
//! It is one `execute_luau` call in the Edit data model, whose template never waits, so everything in
//! an answer was true at one moment and in one place: the one the answer names. During a playtest
//! that is still the place as it is edited, never the running game.
//!
//! Studio's and the place's text is data: it goes in fields or an error's `details`, never in its
//! `message`.

use std::time::SystemTime;

use betterstudio_protocol::OperationError;
use betterstudio_protocol::time::rfc3339;
use betterstudio_toolkit::rig::{Instance, Listing, Rig, TooLong};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};

use crate::StudioAdapter;
use crate::capture::{Place, about, until};
use crate::connection::Answer;
use crate::contract::Feature;
use crate::errors;
use crate::luau;
use crate::probe::InstanceState;
use crate::tools::StudioTool;

/// The template, compiled in (0007 rule 10: templates are versioned with the adapter).
pub const INSPECT_RIG_LUAU: &str = include_str!("../luau/inspect_rig.luau");

/// The template's version, expected back in its answer.
const TEMPLATE: &str = "inspect_rig/1";

const PLACEHOLDER: &str = "__BETTERSTUDIO_PARAMS__";

/// The most instances an inspected one may hold. Studio does nothing else while it is read.
pub const MOST_INSTANCES: usize = 20_000;

/// About the most bytes the template's list may take. A character's takes about 10 KB, and 20,000
/// instances with plain names about 4 MB.
const MOST_LIST_BYTES: usize = 8 * 1024 * 1024;

/// How long Studio lets the template run, in seconds.
const STEP_SECONDS: u64 = 20;

/// What `rig.inspect` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RigRequest {
    /// The Studio to read, from `studio.probe`. Never chosen for the agent.
    pub studio_id: String,
    /// The rig's dot path, such as `Workspace.Dragon`: the model that holds all of it. It is read in
    /// the place as it is edited, also during a playtest.
    pub path: String,
}

/// What was read, and where and when.
#[derive(Debug, Clone, PartialEq)]
pub struct RigRead {
    /// The open place.
    pub place: Place,
    /// Studio's build.
    pub studio_build: Option<String>,
    /// The instance's full name, as Studio spells it.
    pub path: String,
    /// Its class.
    pub class_name: String,
    /// When it was read, as RFC 3339 in UTC.
    pub read_at: String,
    /// Whether a playtest was running.
    pub in_playtest: bool,
    /// What it is made of.
    listing: Listing,
}

impl RigRead {
    /// Says what rig it is. It asks Studio nothing, so it needs no turn there.
    pub fn judge(&self, request: &RigRequest) -> Result<Rig, OperationError> {
        let rig = self.listing.describe();
        rig.map_err(|TooLong| errors::rig_too_long(&request.studio_id, &request.path))
    }
}

/// The template's answer.
#[derive(Debug, Deserialize)]
struct TemplateAnswer {
    template: String,
    place_name: String,
    place_id: f64,
    is_edit: bool,
    #[serde(default)]
    build: Option<String>,
    /// What is at the path, at most 20.
    #[serde(default)]
    found: Vec<Found>,
    /// How many instances it holds, when that is too many.
    #[serde(default)]
    instances: Option<usize>,
    /// Whether its list would take too much.
    #[serde(default)]
    too_long: bool,
    #[serde(default)]
    container: bool,
    #[serde(default)]
    primary: Option<usize>,
    #[serde(default)]
    nodes: Option<Vec<Instance>>,
    /// Why it couldn't read all of it.
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Found {
    path: String,
    class_name: String,
}

impl StudioAdapter {
    /// Reads the instance `request` names, for [`RigRead::judge`]. Ends early, with
    /// `inspect_stopped`, once `stopped` says so; nothing has to be put back.
    ///
    /// It runs Luau in the Edit data model, so the daemon holds the Studio's edit turn.
    pub async fn inspect_rig(
        &self,
        request: &RigRequest,
        stopped: &impl Fn() -> bool,
    ) -> Result<RigRead, OperationError> {
        // On the heap: it is many calls deep, more than a thread's stack holds in a debug build.
        let mut read = Box::pin(self.read_rig(request));
        tokio::select! {
            biased;
            () = until(stopped) => Err(errors::inspect_stopped(&request.studio_id)),
            done = &mut read => done,
        }
    }

    async fn read_rig(&self, request: &RigRequest) -> Result<RigRead, OperationError> {
        let studio_id = request.studio_id.as_str();
        let contract = self.connection().contract().await;
        let contract = contract.map_err(|e| errors::from_call_error(&e))?;
        if !contract.allows(Feature::InspectRig) {
            return Err(errors::feature_off(Feature::InspectRig, &contract));
        }
        let studio = self.listed(studio_id).await?;
        if studio.state == InstanceState::Starting {
            return Err(errors::place_not_open(studio_id));
        }
        if !studio.answers {
            return Err(errors::studio_busy(studio_id));
        }
        let params = json!({
            "path": request.path,
            "most_instances": MOST_INSTANCES,
            "most_bytes": MOST_LIST_BYTES,
        });
        let params = luau::long_bracket(&params.to_string());
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            (
                "code".to_string(),
                json!(INSPECT_RIG_LUAU.replacen(PLACEHOLDER, &params, 1)),
            ),
            ("timeout".to_string(), json!(STEP_SECONDS)),
        ]);
        let answer = self.connection().call(StudioTool::ExecuteLuau, args).await;
        let answer = answer.map_err(|e| errors::from_call_error(&e))?;
        let mut read = read_answer(request, &answer)?;
        read.in_playtest = studio.mode.is_some_and(|mode| mode != "Edit");
        Ok(read)
    }
}

/// The reading in the template's answer.
fn read_answer(request: &RigRequest, answer: &Answer) -> Result<RigRead, OperationError> {
    let tool = StudioTool::ExecuteLuau;
    let reply = &answer.reply;
    let (studio_id, path) = (request.studio_id.as_str(), request.path.as_str());
    if let Some(error) = errors::from_reply(tool, reply, about(studio_id)) {
        return Err(error);
    }
    let unexpected = || errors::unexpected_reply(tool, reply, "the inspect_rig template's answer");
    let read: Option<TemplateAnswer> = serde_json::from_str(reply.text.trim()).ok();
    let read = read.filter(|a| a.template == TEMPLATE && a.is_edit && a.error.is_none());
    let mut read = read.ok_or_else(unexpected)?;
    let found = match (read.found.pop(), read.found.is_empty()) {
        (Some(one), true) => one,
        (None, _) => return Err(errors::no_instance(studio_id, path)),
        (Some(last), false) => {
            read.found.push(last);
            let matches = read.found.iter();
            let matches = matches.map(|f| json!({ "path": f.path, "class_name": f.class_name }));
            let matches = matches.collect();
            let mut error = errors::ambiguous_path(studio_id, path, matches, Vec::new());
            // That one's own message holds the path, which is the place's text too.
            error.message = "`path` names several instances, so BetterStudio can't tell which one is \
                             meant. Rename the others, or name the model that holds the one you mean."
                .into();
            return Err(error);
        }
    };
    if let Some(instances) = read.instances {
        return Err(errors::rig_too_large(
            studio_id,
            path,
            instances,
            MOST_INSTANCES,
        ));
    }
    if read.too_long {
        return Err(errors::rig_too_long(studio_id, path));
    }
    let nodes = read.nodes.ok_or_else(unexpected)?;
    let listing = Listing::new(nodes, read.container, read.primary).ok_or_else(unexpected)?;
    let place_id = read.place_id as u64;
    Ok(RigRead {
        place: Place {
            name: read.place_name,
            place_id: (place_id > 0).then_some(place_id),
        },
        studio_build: read.build,
        path: found.path,
        class_name: found.class_name,
        read_at: rfc3339(SystemTime::now()),
        in_playtest: false,
        listing,
    })
}
