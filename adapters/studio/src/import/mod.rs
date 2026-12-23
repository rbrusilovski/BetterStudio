//! Building a model file in the open test place, and checking one that was built (roadmap 2E,
//! decision 0018): the meshes are made inside Studio, and nothing is uploaded.
//!
//! An import prepares everything in Studio's memory first, with calls that may wait but never
//! change the place. Then one add call that never waits checks what was prepared and puts it in
//! Workspace. Then the model is read back and compared with the file. If the add call's answer is
//! lost, it is never sent again: reading what is there settles whether it landed.

pub mod arrived;
mod compare;
mod plan;
mod script;

use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

use betterstudio_protocol::{ChangeState, OperationError, ResourceId, Warning};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub use compare::Checked;
use compare::{Comparison, Instance};
pub use plan::ImportPlan;
use script::{Stopped, Template};

use crate::StudioAdapter;
use crate::connection::deadline;
use crate::contract::Feature;
use crate::errors;
use crate::probe::InstanceState;
use crate::read::check_text;
use crate::revisions::InDoubt;
use crate::write::in_phase;

/// What an import keeps back of its time for the add call, the read back, and finding out what
/// happened if the add's answer is lost.
const AFTER_PREPARING: Duration = Duration::from_secs(35);
/// How long a call goes on starting parts, or reading them, before it answers. Studio ends a call
/// that takes much longer.
const CALL_SECONDS: u64 = 8;
/// The most mesh or picture data in one call, before base64 (a 12 MB call worked in the trial).
const CALL_BYTES: usize = 4 * 1024 * 1024;
/// The most meshes or pictures in one call.
const CALL_ITEMS: usize = 50;
/// The most parts sent, or instances read, in one call.
const CALL_NODES: usize = 100;
/// The most rays cast in one call.
const CALL_RAYS: usize = 500;
/// How often a read starts again because the model changed under it.
const READ_TRIES: usize = 3;
/// How long to wait before looking again for a model whose add was cut off.
const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// How long a cancelled import may still look at what is in the place: whoever cancelled it is
/// answered within 5 s (decision 0017 rule 6), and Studio may be busy with a prepare call.
const LAST_LOOK: Duration = Duration::from_millis(2500);
/// The most unsettled imports remembered. The oldest then goes to the lost list.
const MOST_IN_DOUBT: usize = 50;
/// The most characters of the model's path in a sentence: a person can move it anywhere.
const PATH_CHARS: usize = 200;

/// What `asset.import` and `asset.check` take.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    /// The Studio to build in, from `studio.probe`.
    pub studio_id: String,
    /// The .glb file, in the project.
    pub file: String,
    /// The model's name in Workspace: 1 to 100 characters. Without one, the file's name.
    #[serde(default)]
    pub name: Option<String>,
    /// Which texture maps to build.
    #[serde(default)]
    pub show: Show,
    /// How exact the collision of every part is.
    #[serde(default)]
    pub collision: Collision,
}

impl ImportRequest {
    /// The model's name: the one given, or the file's without its ending.
    pub fn model_name(&self) -> Result<String, OperationError> {
        let of_file = || {
            let last = self.file.rsplit(['/', '\\']).next().unwrap_or_default();
            last.rsplit_once('.').map_or(last, |(stem, _)| stem)
        };
        let name = self.name.as_deref().unwrap_or_else(of_file);
        let long = name.chars().count() > betterstudio_model_file::MAX_NAME_LENGTH;
        if name.trim().is_empty() || long || name.chars().any(char::is_control) {
            return Err(errors::invalid_input(
                "The model's name must be 1 to 100 characters with no control characters. Give one in `name`.",
            ));
        }
        // An import names its change after the model.
        if ResourceId::parse(name).is_err() {
            return Err(errors::invalid_input(format!(
                "The model can't be called {name:?}: it has a character that can't be seen, such as a joiner. Give another name in `name`."
            )));
        }
        Ok(name.to_string())
    }

    /// What to build of the file.
    pub fn options(&self) -> ImportOptions {
        ImportOptions {
            show: self.show,
            collision: self.collision,
        }
    }
}

/// Which texture maps to build. Studio can't show every map in Edit and the color in a playtest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    /// Only the color, which shows in Edit and in a playtest.
    #[default]
    Color,
    /// Color, normal, roughness and metalness, which show only in Edit.
    AllMaps,
}

/// How exact a part's collision is. It is a box, a simple shape or a copy of the mesh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Collision {
    /// Studio's own middle way.
    #[default]
    Default,
    /// A box around the part. The quickest.
    Box,
    /// One shape without hollows around the part. A flat part may get no
    /// collision (seen on one part, in Studio 0.751 on macOS). The import then says that it differs.
    Hull,
    /// The closest to the mesh, and slow: a large mesh can take longer than one call may.
    Precise,
}

impl Collision {
    fn studio_name(self) -> &'static str {
        match self {
            Collision::Default => "Default",
            Collision::Box => "Box",
            Collision::Hull => "Hull",
            Collision::Precise => "PreciseConvexDecomposition",
        }
    }
}

/// What to build of a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportOptions {
    /// Which maps.
    pub show: Show,
    /// Which collision.
    pub collision: Collision,
}

/// What is in Studio, compared with the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelResult {
    /// A dry run: nothing was sent to Studio.
    Planned,
    /// Everything the import makes of the file is there, and all that was read back is right.
    /// `left_out` names what it doesn't make, or makes a little differently.
    Matches,
    /// Something is missing, different, or couldn't be read: see `differences`.
    Differs,
    /// The parts are there, but their meshes are gone, as after the place is saved and reopened.
    Empty,
    /// The model isn't in the place, and nothing in Workspace has its name.
    NotThere,
    /// This import added nothing, and something else in Workspace has the name. It wasn't compared:
    /// `asset.check` does that.
    NameTaken,
    /// This import added nothing. Studio couldn't be read, so nobody can say what else has the name.
    NotAdded,
    /// Nobody can tell whether the model is in the place, or whether it is right.
    Unknown,
}

/// The file a model was, or would be, built from.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SourceFile {
    /// The path given.
    pub path: String,
    /// The SHA-256 of its bytes.
    pub sha256: String,
    /// Its size.
    pub bytes: u64,
    /// The program that made it, as the file claims.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub made_with: Option<String>,
}

/// How much the file needs in Studio.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ModelSize {
    /// Objects in the file.
    pub objects: usize,
    /// Instances in Studio, with the model itself. An object with several materials is a model
    /// with one part for each.
    pub instances: usize,
    /// Mesh parts.
    pub parts: usize,
    /// Triangles in all of them.
    pub triangles: usize,
}

/// One way the model in Studio isn't what the file says.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Difference {
    /// The object's name.
    pub object: String,
    /// Its place in `objects`; for something unexpected, its place among what was read.
    pub index: usize,
    /// What differs: `missing`, `unexpected`, `empty`, `unreadable`, or what was compared, such as
    /// `position`, `size` or `color`. Positions and sizes are in studs, and colors in sRGB bytes.
    pub what: String,
    /// What the file says.
    pub expected: Value,
    /// What Studio has; null for nothing.
    pub found: Value,
}

/// Something of the file that isn't built, or not quite as the file has it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct LeftOutItem {
    /// `object`, `mesh`, `material`, `image`, `animation`, `scene` or `file`.
    pub kind: String,
    /// Its number in the file, from 0.
    pub index: usize,
    /// Its name.
    pub name: String,
    /// Why the import doesn't build it, or how it builds it instead.
    pub detail: String,
    /// `true`: the import builds it, but not quite as the file has it, to fit in Studio, such as
    /// with a shorter name. `false`: it doesn't build it.
    pub changed: bool,
}

/// A list that can be long, and is then shortened in an answer.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Listed<T> {
    /// How many there are.
    pub total: usize,
    /// The first of them, or all.
    pub first: Vec<T>,
    /// The file in the project that lists every one, when `first` doesn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_in: Option<String>,
}

impl<T> Listed<T> {
    fn new(all: Vec<T>) -> Self {
        Self {
            total: all.len(),
            first: all,
            all_in: None,
        }
    }

    /// Keeps the first `most`, if there are more, and says that `file` has them all.
    pub fn shorten(&mut self, most: usize, file: Option<&str>) {
        if self.first.len() > most {
            self.first.truncate(most);
        }
        if self.first.len() < self.total {
            self.all_in = file.map(String::from);
        }
    }
}

/// One instance the file asks for, as Studio has it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BuiltObject {
    /// Its place in this list, which `parent` refers to. The model itself is 0.
    pub index: usize,
    /// Its name.
    pub name: String,
    /// The place of its parent in this list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    /// Its class in Studio; empty if it isn't there.
    pub class: String,
    /// Whether everything read of it matches the file.
    pub matches: bool,
    /// Its origin in the place, in studs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 3]>,
    /// A part's size along its own axes, in studs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 3]>,
    /// A part's triangles, counted in Studio.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// A part's `CollisionFidelity`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision: Option<String>,
    /// Whether a ray hits the part. One ray doesn't tell the kinds of collision apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid: Option<bool>,
    /// A part whose mesh is gone.
    pub empty: bool,
}

impl BuiltObject {
    fn missing(index: usize, name: &str, parent: Option<usize>) -> Self {
        Self {
            index,
            name: name.to_string(),
            parent,
            class: String::new(),
            matches: false,
            position: None,
            size: None,
            triangles: None,
            collision: None,
            solid: None,
            empty: false,
        }
    }
}

/// What a locally built model is, whatever became of it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct LocalBuild {
    /// Always false: BetterStudio has no way to upload.
    pub uploaded: bool,
    /// Always null: a local build is no Roblox asset.
    pub roblox_asset_id: Option<u64>,
    /// What it can be used for.
    pub good_for: Vec<String>,
    /// What it can't be used for, and what is lost when the place is saved.
    pub not_good_for: Vec<String>,
    /// Units and directions.
    pub units: String,
}

impl LocalBuild {
    /// `whole` if nothing of the file is left out.
    fn new(show: Show, whole: bool) -> Self {
        let color = show == Show::Color;
        let good = if color {
            "Judging its shape, size, collision and color, in Edit and in a playtest of this place."
        } else {
            "Judging its shape, size, collision and the texture maps built for it in Edit, and its shape and collision in a playtest."
        };
        let maps = if color {
            "Judging normal, roughness or metalness maps: they aren't built. show: all_maps builds those that fit in Studio, for Edit."
        } else {
            "Judging its color in a playtest: none of its texture maps shows there."
        };
        let mut not_good_for = Vec::new();
        if !whole {
            not_good_for.push(
                "Judging what `left_out` names with `changed: false`: it isn't built.".into(),
            );
        }
        not_good_for.extend([
            "Keeping. Once the place is saved and reopened, its meshes and textures are gone: only empty parts with their names, places, sizes and collision are left.".into(),
            "Publishing, or using in another place: it is no Roblox asset. Such a prop has to be imported by hand.".into(),
            maps.into(),
            // For nearly every material, so it is said once and not in `left_out`.
            "Judging how metallic or rough it looks where the file only has numbers for that: they are never built, and the surface is smooth plastic. Only pictures of metalness and roughness can be, with show: all_maps.".into(),
            "A picture taken in the first seconds of a playtest: Studio draws textures late there.".into(),
        ]);
        Self {
            uploaded: false,
            roblox_asset_id: None,
            good_for: vec![good.into()],
            not_good_for,
            units: "One unit in the file is one stud, and directions are the file's own. Every part is anchored.".into(),
        }
    }
}

/// What `asset.import` and `asset.check` answer.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ModelReport {
    /// What is in Studio, compared with the file.
    pub result: ModelResult,
    /// The same in a sentence or two.
    pub summary: String,
    /// How far the import got. Not there for `asset.check`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<ChangeState>,
    /// The Studio.
    pub studio_id: String,
    /// The model's name.
    pub name: String,
    /// Where it was found, if it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The file.
    pub file: SourceFile,
    /// What the file needs in Studio.
    pub needs: ModelSize,
    /// What a local build is and isn't.
    pub local_build: LocalBuild,
    /// What in Studio isn't as the file has it. Never empty when `result` is `differs`.
    pub differences: Listed<Difference>,
    /// What of the file isn't built, or is built a little differently to fit in Studio.
    pub left_out: Listed<LeftOutItem>,
    /// Every instance the file asks for, as read from Studio. Empty when nothing was read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<BuiltObject>,
}

/// How an import ended.
#[derive(Debug)]
pub struct ImportOutcome {
    /// What to answer.
    pub report: ModelReport,
    /// How far the one change, adding the model, got; `None` if the place wasn't changed.
    pub change: Option<ChangeState>,
    /// What went wrong.
    pub errors: Vec<OperationError>,
    /// What else the agent should know.
    pub warnings: Vec<Warning>,
    /// What the read back compared, if it ran.
    pub checks: Vec<Checked>,
}

/// An import whose add call was cut off and that no read has settled (decision 0018 rule 4).
#[derive(Debug, Clone)]
pub(crate) struct InDoubtImport {
    studio_id: String,
    key: String,
    name: String,
    error: OperationError,
    since: SystemTime,
    cut_off: Instant,
}

/// What became of an import whose add call was cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settled {
    /// The model was added.
    Landed,
    /// It wasn't, and won't be.
    NotLanded,
    /// Studio forgot the run, so nothing can say.
    Lost,
    /// Not yet known: a later read can still settle it.
    Not,
}

/// A page of `import_read.luau`'s answer.
#[derive(Debug, Deserialize)]
struct Page {
    /// `preparing`, `prepared`, `added` or `gone`.
    run: String,
    /// How many models it found.
    found: usize,
    /// How many children of Workspace have the name.
    names: usize,
    path: Option<String>,
    file: Option<String>,
    total: Option<usize>,
    shape_of_tree: Option<u64>,
    #[serde(default)]
    instances: Vec<Instance>,
    #[serde(default)]
    solid: Vec<bool>,
}

/// A model as it was read and compared.
struct Seen {
    path: String,
    /// The checksum of the file it was built from, as noted on it.
    file: String,
    names: usize,
    comparison: Comparison,
}

/// How to look at the place once an import has ended without adding its model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// The add call was never sent.
    Free,
    /// The same, and somebody waits for the answer: no longer than [`LAST_LOOK`].
    Short,
    /// The add call was sent, and it is known that it added nothing.
    AfterAdd,
    /// The add call was sent, and only this look can say whether it added the model.
    Decides,
}

/// Which model to read.
#[derive(Clone, Copy)]
enum Which<'a> {
    /// The one this run added, wherever it is now.
    Run(&'a str),
    /// The one with the plan's name in Workspace.
    Named,
}

impl StudioAdapter {
    /// What no wait for the Studio's edit turn can change.
    pub async fn refuse_import_early(&self, studio_id: &str) -> Result<(), OperationError> {
        check_text("studio_id", studio_id, 256)?;
        self.check_tools(Feature::AssetImport).await?;
        let studio = self.listed(studio_id).await?;
        let known = studio.answers && studio.state == InstanceState::Ready;
        if known && !studio.has_fixture_copy_open() {
            return Err(errors::import_refused(studio_id, "", "not_a_fixture", None));
        }
        Ok(())
    }

    /// Refuses unless Studio lists `studio_id` in Edit mode with a fixture copy open.
    async fn check_place(&self, studio_id: &str, name: &str) -> Result<(), OperationError> {
        if self.is_winding_down() {
            return Err(errors::import_cut_short(studio_id));
        }
        let studio = self.listed(studio_id).await?;
        if studio.state == InstanceState::Starting {
            return Err(errors::place_not_open(studio_id));
        }
        if !studio.answers {
            return Err(errors::studio_busy(studio_id));
        }
        let refused = |why| Err(errors::import_refused(studio_id, name, why, None));
        if !studio.has_fixture_copy_open() {
            return refused("not_a_fixture");
        }
        if studio.mode.as_deref() != Some("Edit") {
            return refused("not_edit");
        }
        Ok(())
    }

    /// Builds the model (`asset.import`). The caller holds the Studio's edit turn, unless it is a
    /// dry run, which calls nothing.
    ///
    /// Once `stop` is done, the import ends with the error it gives, if the model isn't being added
    /// yet: a prepare call that is out is left alone, since it can't change the place. From the add
    /// call on, `stop` isn't looked at. The import goes on to its end, because only that says what
    /// is there. `may_add` is asked right before that call, and its error ends the import instead.
    pub async fn import_model(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        file: SourceFile,
        dry_run: bool,
        stop: impl Future<Output = OperationError>,
        may_add: impl FnOnce() -> Result<(), OperationError>,
    ) -> ImportOutcome {
        let mut out = ImportOutcome {
            report: report(plan, studio_id, file),
            change: Some(ChangeState::Planned),
            errors: Vec::new(),
            warnings: Vec::new(),
            checks: Vec::new(),
        };
        out.report.state = Some(ChangeState::Planned);
        if plan.thin_parts > 0 {
            out.warnings.push(warning(format!(
                "A side of a part can't be under 0.001 studs. {} of the parts would have one that is, so the import makes it 0.001 studs.",
                plan.thin_parts
            )));
        }
        if let Err(error) = check_text("studio_id", studio_id, 256) {
            out.change = None;
            out.errors.push(error);
            return out;
        }
        if dry_run {
            out.report.result = ModelResult::Planned;
            let text = "Dry run: the file can be built. Nothing was sent to Studio, so whether the name is free wasn't checked.";
            out.report.summary = joined([Some(text.into()), left_out(plan), None]);
            return out;
        }
        out.change = None;
        out.report.state = None;
        let key = Uuid::new_v4().simple().to_string();
        let end = deadline::phase_end().and_then(|end| end.checked_sub(AFTER_PREPARING));
        let mut look = Look::Free;
        // Asked first each time, so that nothing is added once it is asked for.
        let cut_short = async {
            let error = stop.await;
            look = Look::Short;
            Err(error)
        };
        let prepare = async {
            let prepare = self.prepare(plan, studio_id, &key, &mut out.warnings);
            in_phase(end, prepare).await.map_err(|error| match end {
                Some(end) if ran_out(&error, end) => errors::import_out_of_time(studio_id, &error),
                _ => error,
            })
        };
        let prepared = self.unless(cut_short, prepare).await;
        let prepared = prepared.and_then(|()| {
            look = Look::Short;
            may_add()
        });
        let ended = match prepared {
            Err(error) => Some((error, look)),
            Ok(()) => match self.add(plan, studio_id, &key).await {
                Ok(()) => None,
                Err(Stopped::Before(error)) => Some((error, Look::AfterAdd)),
                Err(Stopped::Gone(error)) => Some((error, Look::Decides)),
                Err(Stopped::Unsure(error)) => {
                    let settled =
                        Box::pin(self.settle_cut_off(plan, studio_id, &key, &error)).await;
                    match settled {
                        Settled::Landed => {
                            out.warnings.push(added_after_all(&error));
                            None
                        }
                        Settled::NotLanded => Some((error, Look::AfterAdd)),
                        Settled::Lost | Settled::Not => {
                            unknown(plan, settled, error, &mut out);
                            return out;
                        }
                    }
                }
            },
        };
        if let Some((error, look)) = ended
            && !self
                .is_there_after_all(plan, studio_id, &key, error, look, &mut out)
                .await
        {
            return out;
        }
        out.change = Some(ChangeState::Synced);
        Box::pin(self.read_back(plan, studio_id, &key, &mut out)).await;
        out.report.state = out.change;
        out
    }

    /// Makes everything in Studio's memory. The place isn't changed.
    async fn prepare(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        key: &str,
        warnings: &mut Vec<Warning>,
    ) -> Result<(), OperationError> {
        self.check_tools(Feature::AssetImport).await?;
        self.check_place(studio_id, &plan.name).await?;
        let keep = self.settle_earlier(studio_id, warnings).await;
        let base = json!({
            "key": key,
            "name": plan.name,
            "sha256": plan.sha256,
            "keep": keep,
            "all_maps": plan.options.show == Show::AllMaps,
            "collision": plan.options.collision.studio_name(),
            "seconds": CALL_SECONDS,
        });
        let step = async |step: &str, more: Value, data: &str| {
            if self.is_winding_down() {
                return Err(errors::import_cut_short(studio_id));
            }
            let mut params = base.clone();
            params["step"] = json!(step);
            for (field, value) in more.as_object().into_iter().flatten() {
                params[field] = value.clone();
            }
            self.import_call(studio_id, &plan.name, Template::Prepare, params, data)
                .await
                .map_err(Stopped::error)
        };
        let refused = |what: &str, studio_text: Option<&str>| {
            errors::import_not_prepared(studio_id, &plan.name, what, studio_text)
        };
        step("begin", json!({}), "").await?;

        let mut at = 0;
        while at < plan.shapes.len() {
            let rest = &plan.shapes[at..];
            let sizes = rest.iter().map(|s| s.data.len());
            let some = &rest[..script::fitting(sizes, CALL_BYTES, CALL_ITEMS)];
            let data = script::shapes_data(some);
            let answer = step("meshes", json!({ "count": some.len() }), &data).await?;
            if let Some((i, why)) = script::failed_at(&answer) {
                let name = some.get(i).map_or("", |s| s.name.as_str());
                return Err(refused(&format!("the mesh {name}"), Some(why)));
            }
            for (i, shape) in some.iter().enumerate() {
                if answer["done"][i] != json!(shape.triangles) {
                    let what = format!(
                        "the mesh {} as the file has it: {} triangles were sent, and Studio holds {}",
                        shape.name,
                        shape.triangles,
                        answer["done"][i].as_u64().unwrap_or(0)
                    );
                    return Err(refused(&what, None));
                }
            }
            at += some.len();
        }

        let mut at = 0;
        while at < plan.pictures.len() {
            let rest = &plan.pictures[at..];
            let sizes = rest.iter().map(|p| p.rgba.len());
            let some = &rest[..script::fitting(sizes, CALL_BYTES, CALL_ITEMS)];
            let sizes: Vec<[u32; 2]> = some.iter().map(|p| [p.width, p.height]).collect();
            let data = script::pictures_data(some);
            let answer = step("pictures", json!({ "sizes": sizes }), &data).await?;
            if let Some((i, why)) = script::failed_at(&answer) {
                return Err(refused(&format!("picture {}", at + i), Some(why)));
            }
            at += some.len();
        }

        let mut at = 0;
        while at < plan.nodes.len() {
            let some = &plan.nodes[at..plan.nodes.len().min(at + CALL_NODES)];
            let nodes: Vec<Value> = some.iter().map(script::node).collect();
            let answer = step("parts", json!({ "nodes": nodes }), "").await?;
            if let Some((i, why)) = script::failed_at(&answer) {
                let name = some.get(i).map_or("", |n| n.name.as_str());
                return Err(refused(&format!("{name:?}"), Some(why)));
            }
            let sizes = answer["done"].as_array().cloned().unwrap_or_default();
            if sizes.is_empty() {
                return Err(refused("any part, and gave no reason", None));
            }
            for (node, size) in some.iter().zip(&sizes) {
                let Some(part) = &node.part else { continue };
                let size = <[f64; 3]>::deserialize(size).unwrap_or([f64::NAN; 3]);
                let off = |i: usize| (size[i] - part.size[i]).abs();
                if !(0..3).all(|i| off(i) <= 0.001 + 1e-6) {
                    let what = format!(
                        "{:?} at its size: the file says {:?} studs, and Studio made it {size:?}",
                        node.name, part.size
                    );
                    return Err(refused(&what, None));
                }
            }
            at += sizes.len();
        }
        step("end", json!({}), "").await?;
        // A playtest may have started meanwhile, or another place opened.
        self.check_place(studio_id, &plan.name).await
    }

    /// The one call that changes the place.
    async fn add(&self, plan: &ImportPlan, studio_id: &str, key: &str) -> Result<(), Stopped> {
        let params = json!({ "key": key, "name": plan.name, "instances": plan.nodes.len() });
        let answer = self.import_call(studio_id, &plan.name, Template::Add, params, "");
        answer.await.map(|_| ())
    }

    /// After an import that seems to have added nothing: looks what is in the place now. `true` if
    /// this import's model was added after all, whatever Studio said. Otherwise the outcome
    /// says that nothing was added, and what has the name.
    async fn is_there_after_all(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        key: &str,
        mut error: OperationError,
        look: Look,
        out: &mut ImportOutcome,
    ) -> bool {
        let seen = self.import_look(plan, studio_id, Which::Run(key), 0, None);
        let seen = match look {
            // Not a time limit of the call itself: other agents' calls may be on the same server,
            // and it is given up on when a call runs out of time.
            Look::Short => {
                let cut_short = async {
                    tokio::time::sleep(LAST_LOOK).await;
                    Err(errors::studio_busy(studio_id))
                };
                self.unless(cut_short, seen).await
            }
            Look::Free | Look::AfterAdd | Look::Decides => seen.await,
        };
        if look == Look::Decides && seen.is_err() {
            // A later look, such as asset.check's, can still settle it.
            self.remember(in_doubt(plan, studio_id, key, &error));
            unknown(plan, Settled::Not, error, out);
            return false;
        }
        let (there, result, says) = match &seen {
            // It may be gone again, but the mark says that it was added.
            Ok(page) if page.found > 0 || page.run == "added" => {
                out.warnings.push(added_after_all(&error));
                return true;
            }
            Ok(page) if page.names > 0 => (
                "other",
                ModelResult::NameTaken,
                "and what Workspace has under that name isn't from this import",
            ),
            Ok(_) => (
                "not_there",
                ModelResult::NotThere,
                "and Workspace has nothing with that name",
            ),
            Err(_) => (
                "not_read",
                ModelResult::NotAdded,
                "but Studio couldn't be read to say what else is there",
            ),
        };
        if look == Look::AfterAdd && seen.is_err() {
            error.retriable = false;
        }
        error.message = format!(
            "{} The model was not added to the place, {says}.",
            sentence(&error.message)
        );
        if let Some(details) = &mut error.details {
            details["model_now"] = json!(there);
        }
        out.report.result = result;
        out.report.summary = error.message.clone();
        out.errors.push(error);
        false
    }

    /// Reads the model that was added and compares it.
    async fn read_back(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        key: &str,
        out: &mut ImportOutcome,
    ) {
        let error = match self.read_model(plan, studio_id, Which::Run(key)).await {
            Ok(Some(seen)) => {
                fill(&mut out.report, plan, &seen);
                out.checks = seen.comparison.checks;
                if out.report.result == ModelResult::Matches {
                    out.change = Some(ChangeState::Verified);
                    return;
                }
                OperationError {
                    code: betterstudio_protocol::ErrorCode::Internal,
                    message: format!(
                        "The model was added, but what Studio has isn't what the file says. {}",
                        out.report.summary
                    ),
                    resource: None,
                    details: Some(json!({
                        "reason": "differs",
                        "differences": out.report.differences.total,
                    })),
                    retriable: false,
                }
            }
            Ok(None) => {
                out.report.result = ModelResult::NotThere;
                out.report.summary = "The model was added, but it isn't in the place any more: it was removed or undone before it could be read back.".into();
                OperationError {
                    code: betterstudio_protocol::ErrorCode::Internal,
                    message: out.report.summary.clone(),
                    resource: None,
                    details: Some(json!({ "reason": "removed" })),
                    retriable: false,
                }
            }
            Err(mut error) => {
                out.report.result = ModelResult::Unknown;
                error.message = format!(
                    "The model was added, but it couldn't be read back, so nobody can say that it is right. {} Run asset.check with the same input; don't import it again.",
                    sentence(&error.message)
                );
                error.retriable = false;
                out.report.summary = error.message.clone();
                error
            }
        };
        out.errors.push(error);
    }

    /// Compares the model in the place with the file (`asset.check`), and settles an import with
    /// that name whose outcome is unknown.
    pub async fn check_model(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        file: SourceFile,
    ) -> Result<(ModelReport, Vec<Warning>), OperationError> {
        check_text("studio_id", studio_id, 256)?;
        self.check_tools(Feature::AssetImport).await?;
        self.check_place(studio_id, &plan.name).await?;
        let mut report = report(plan, studio_id, file);
        let mut warnings = Vec::new();
        let mut unsettled = false;
        let earlier: Vec<InDoubtImport> = (self.imports().iter())
            .filter(|i| i.studio_id == studio_id && i.name == plan.name)
            .cloned()
            .collect();
        for import in earlier {
            let settled = self.settle(&import, true).await;
            unsettled |= settled == Settled::Not;
            warnings.push(said_of(&import, settled));
        }
        let mut seen = self.read_model(plan, studio_id, Which::Named).await?;
        // An add from a daemon that has just ended leaves no note here, and can still be on its way.
        let quiet = self.connection().quiet_since();
        let wait = quiet.map(|quiet| {
            let sure = quiet + self.connection().config().settle_after;
            sure.saturating_duration_since(Instant::now())
        });
        if let (None, Some(wait)) = (&seen, wait.filter(|wait| !wait.is_zero())) {
            tokio::time::sleep(wait).await;
            seen = self.read_model(plan, studio_id, Which::Named).await?;
        }
        match seen {
            Some(seen) => {
                fill(&mut report, plan, &seen);
                if seen.names > 1 {
                    warnings.push(warning(format!(
                        "Workspace has {} things named {:?}; this is about the first.",
                        seen.names, plan.name
                    )));
                }
                if !seen.file.is_empty() && seen.file != plan.sha256 {
                    warnings.push(warning(
                        "It was built from a file with another checksum, so the file changed since, or it is another file.".into(),
                    ));
                }
            }
            None if unsettled => {
                report.result = ModelResult::Unknown;
                report.summary = "The model isn't in Workspace now, but an earlier import of it may still land. Check again in some seconds.".into();
            }
            None => {
                report.result = ModelResult::NotThere;
                report.summary = format!("Workspace has nothing named {:?}.", plan.name);
            }
        }
        Ok((report, warnings))
    }

    /// Reads a model whole, and compares it. `None` if it isn't there.
    async fn read_model(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        which: Which<'_>,
    ) -> Result<Option<Seen>, OperationError> {
        'again: for _ in 0..READ_TRIES {
            let mut instances: Vec<Instance> = Vec::new();
            let mut first: Option<Page> = None;
            loop {
                let from = instances.len();
                let mut page = self.import_look(plan, studio_id, which, from, None).await?;
                if page.found == 0 {
                    return Ok(None);
                }
                if first.as_ref().is_some_and(|f| !same_tree(f, &page)) {
                    continue 'again;
                }
                let read = std::mem::take(&mut page.instances);
                let none = read.is_empty();
                instances.extend(read);
                let total = page.total.unwrap_or(0);
                first.get_or_insert(page);
                if instances.len() >= total || none {
                    break;
                }
            }
            let first = first.expect("one page at least");
            let matched = compare::match_up(plan, &instances);
            let mut solid = BTreeMap::new();
            let rays: Vec<(usize, [f64; 6])> = plan
                .nodes
                .iter()
                .zip(&matched)
                .filter_map(|(node, found)| {
                    let (from, way) = node.part.as_ref()?.ray;
                    let ray = [from[0], from[1], from[2], way[0], way[1], way[2]];
                    Some(((*found)?, ray))
                })
                .collect();
            let mut left = &rays[..];
            while !left.is_empty() {
                let some = &left[..left.len().min(CALL_RAYS)];
                let asked = some
                    .iter()
                    .map(|(i, ray)| json!({ "index": i, "ray": ray }));
                let asked = Some(asked.collect());
                let page = self.import_look(plan, studio_id, which, 0, asked).await?;
                if page.found == 0 || !same_tree(&first, &page) {
                    continue 'again;
                }
                // It stops when its time is up, and is asked for the rest again.
                let done = page.solid.len().min(some.len());
                solid.extend(some.iter().map(|(i, _)| *i).zip(page.solid));
                if done == 0 {
                    break;
                }
                left = &left[done..];
            }
            return Ok(Some(Seen {
                path: first.path.unwrap_or_default(),
                file: first.file.unwrap_or_default(),
                names: first.names,
                comparison: compare::compare(plan, &instances, &matched, &solid),
            }));
        }
        Err(errors::model_keeps_changing(studio_id))
    }

    /// One read call.
    async fn import_look(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        which: Which<'_>,
        from: usize,
        rays: Option<Vec<Value>>,
    ) -> Result<Page, OperationError> {
        let mut params = json!({
            "name": plan.name,
            "from": from,
            "page": CALL_NODES,
            "seconds": CALL_SECONDS,
            "most": plan.nodes.len() * 2 + 200,
        });
        if let Which::Run(key) = which {
            params["key"] = json!(key);
        }
        if let Some(rays) = rays {
            params["rays"] = json!(rays);
        }
        self.import_read(studio_id, &plan.name, params).await
    }

    async fn read_import(&self, import: &InDoubtImport) -> Result<Page, OperationError> {
        let params = json!({
            "key": import.key, "name": import.name,
            "from": 0, "page": 0, "seconds": CALL_SECONDS, "most": 1,
        });
        self.import_read(&import.studio_id, &import.name, params)
            .await
    }

    async fn import_read(
        &self,
        studio_id: &str,
        name: &str,
        params: Value,
    ) -> Result<Page, OperationError> {
        let answer = self
            .import_call(studio_id, name, Template::Read, params, "")
            .await
            .map_err(Stopped::error)?;
        Page::deserialize(&answer)
            .map_err(|e| errors::template_reply_unreadable(&e.to_string(), &answer.to_string()))
    }

    fn imports(&self) -> std::sync::MutexGuard<'_, Vec<InDoubtImport>> {
        self.imports.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many imports have an unknown outcome that no read has settled, in one Studio or all.
    pub fn imports_in_doubt(&self, studio_id: Option<&str>) -> usize {
        let imports = self.imports();
        let wanted = |i: &&InDoubtImport| studio_id.is_none_or(|id| id == i.studio_id);
        imports.iter().filter(wanted).count()
    }

    /// Notes that the add call was cut off, then looks whether it landed.
    async fn settle_cut_off(
        &self,
        plan: &ImportPlan,
        studio_id: &str,
        key: &str,
        error: &OperationError,
    ) -> Settled {
        let import = in_doubt(plan, studio_id, key, error);
        self.remember(import.clone());
        self.settle(&import, true).await
    }

    /// Notes an import whose outcome is unknown, for a later read to settle.
    fn remember(&self, import: InDoubtImport) {
        let oldest = {
            let mut imports = self.imports();
            imports.push(import);
            (imports.len() > MOST_IN_DOUBT).then(|| imports.remove(0))
        };
        if let Some(oldest) = oldest {
            self.lose(&oldest);
        }
    }

    /// Settles the earlier imports in this Studio that it can, with one look each, and gives the
    /// keys of the rest: what Studio remembers of those must stay.
    async fn settle_earlier(&self, studio_id: &str, warnings: &mut Vec<Warning>) -> Vec<String> {
        let earlier: Vec<InDoubtImport> = (self.imports().iter())
            .filter(|i| i.studio_id == studio_id)
            .cloned()
            .collect();
        let mut keep = Vec::new();
        for import in earlier {
            let settled = self.settle(&import, false).await;
            warnings.push(said_of(&import, settled));
            if settled == Settled::Not {
                keep.push(import.key);
            }
        }
        keep
    }

    /// Reads what became of an import whose add call was cut off, and forgets it once that is
    /// known. The mark, or the model, means it landed. What was prepared still there without the
    /// mark means it didn't, but only once nothing can still hand Studio the call: 5 s after the
    /// cut-off, and after the server it was given to has gone. With `wait`, it looks until then.
    async fn settle(&self, import: &InDoubtImport, wait: bool) -> Settled {
        let config = self.connection().config();
        let end = Instant::now() + config.recovery_budget;
        let settled = deadline::within(end, async {
            loop {
                let quiet = self.connection().quiet_since();
                let sure = cant_land_after(quiet, import.cut_off, config.settle_after);
                let started = Instant::now();
                match self.read_import(import).await {
                    Ok(page) if page.run == "added" || page.found > 0 => return Settled::Landed,
                    Ok(page) if page.run == "gone" => return Settled::Lost,
                    Ok(_) if sure.is_some_and(|sure| started >= sure) => return Settled::NotLanded,
                    Ok(_) | Err(_) => {}
                }
                let until = sure.map_or(LOOK_AGAIN, |sure| {
                    sure.saturating_duration_since(Instant::now())
                        .max(LOOK_AGAIN)
                });
                let room = deadline::time_left().is_none_or(|left| left > until);
                if !wait || !room || self.is_winding_down() {
                    return Settled::Not;
                }
                tokio::time::sleep(until).await;
            }
        })
        .await;
        if settled != Settled::Not {
            self.imports().retain(|i| i.key != import.key);
        }
        if settled == Settled::Lost {
            self.lose(import);
        }
        settled
    }

    fn lose(&self, import: &InDoubtImport) {
        let record = InDoubt {
            operation: "asset.import".into(),
            properties: Vec::new(),
            error: import.error.clone(),
            since: import.since,
            cut_off: import.cut_off,
        };
        let path = format!("Workspace.{}", import.name);
        self.revisions()
            .lose_import(&import.studio_id, &import.key, &path, record);
    }
}

/// From when on a cut-off add can't land any more: some time after the cut-off, and after every server
/// that was given up on has gone. `None` while one still runs, because it may hold the call.
fn cant_land_after(
    quiet_since: Option<Instant>,
    cut_off: Instant,
    settle_after: Duration,
) -> Option<Instant> {
    quiet_since.map(|quiet| quiet.max(cut_off) + settle_after)
}

fn same_tree(a: &Page, b: &Page) -> bool {
    (a.total, a.shape_of_tree, &a.path) == (b.total, b.shape_of_tree, &b.path)
}

fn in_doubt(
    plan: &ImportPlan,
    studio_id: &str,
    key: &str,
    error: &OperationError,
) -> InDoubtImport {
    InDoubtImport {
        studio_id: studio_id.to_string(),
        key: key.to_string(),
        name: plan.name.clone(),
        error: error.clone(),
        since: SystemTime::now(),
        cut_off: Instant::now(),
    }
}

/// Whether a prepare call failed because the import's own time was up, not Studio's.
fn ran_out(error: &OperationError, end: Instant) -> bool {
    let of_time = error.code == betterstudio_protocol::ErrorCode::Timeout;
    let not_sent = (error.details.as_ref()).is_some_and(|d| d["reason"] == "deadline");
    of_time && (not_sent || Instant::now() >= end)
}

fn added_after_all(error: &OperationError) -> Warning {
    warning(format!(
        "The answer of the call that added the model was lost, or wrong ({}), but Studio shows that it was added.",
        error.message.trim_end_matches('.')
    ))
}

/// Text that another sentence can follow.
fn sentence(text: &str) -> String {
    let ended = text.ends_with(['.', '!', '?']);
    format!("{text}{}", if ended { "" } else { "." })
}

fn warning(message: String) -> Warning {
    Warning {
        message,
        resource: None,
    }
}

fn said_of(import: &InDoubtImport, settled: Settled) -> Warning {
    let became = match settled {
        Settled::Landed => "was added after all",
        Settled::NotLanded => "was never added",
        Settled::Lost => "can't be settled any more, because Studio forgot it",
        Settled::Not => "is still unknown: it may yet appear in the place",
    };
    warning(format!(
        "An earlier import of {:?} into this Studio was cut off. It {became}.",
        import.name
    ))
}

/// A report before anything is known.
fn report(plan: &ImportPlan, studio_id: &str, file: SourceFile) -> ModelReport {
    ModelReport {
        result: ModelResult::Unknown,
        summary: String::new(),
        state: None,
        studio_id: studio_id.to_string(),
        name: plan.name.clone(),
        path: None,
        file,
        needs: ModelSize {
            objects: plan.objects,
            instances: plan.nodes.len(),
            parts: plan.parts().count(),
            triangles: plan.triangles(),
        },
        local_build: LocalBuild::new(
            plan.options.show,
            plan.left_out.iter().all(|item| item.changed),
        ),
        differences: Listed::new(Vec::new()),
        left_out: Listed::new(plan.left_out.clone()),
        objects: Vec::new(),
    }
}

/// Puts what was read and compared in the report.
fn fill(report: &mut ModelReport, plan: &ImportPlan, seen: &Seen) {
    let c = &seen.comparison;
    let parts = plan.parts().count();
    let instances = plan.nodes.len();
    report.path = Some(seen.path.clone());
    let path = end_of(&seen.path);
    report.differences = Listed::new(c.differences.clone());
    report.objects.clone_from(&c.objects);
    let whole = c.differences.is_empty()
        && (c.checks.iter())
            .all(|check| check.result == betterstudio_protocol::evidence::EvidenceResult::Pass);
    let right = c.objects.iter().filter(|o| o.matches).count();
    (report.result, report.summary) = if whole {
        let built = format!(
            "All {instances} instances this import makes of the file ({parts} parts, {} triangles) are in {path} and {}.",
            plan.triangles(),
            if plan.left_out.is_empty() {
                "match it"
            } else {
                "are as they were planned"
            }
        );
        let local = "This is a local build: it isn't on Roblox, and its meshes and textures are lost when the place is saved and reopened.";
        let text = [Some(built), left_out(plan), Some(local.into())];
        (ModelResult::Matches, joined(text))
    } else if parts > 0 && c.empty_parts == parts {
        let text = format!(
            "{path} is there, but empty: all {parts} parts lost their meshes, as they do when a place is saved and reopened. Build it again under another name, or remove this one first."
        );
        (ModelResult::Empty, text)
    } else {
        let count = |what: &str| c.differences.iter().filter(|d| d.what == what).count();
        let text = format!(
            "{right} of {instances} instances in {path} match the file. {} missing, {} unexpected, {} empty, and {} differences in all.",
            count("missing"),
            count("unexpected"),
            c.empty_parts,
            c.differences.len()
        );
        (
            ModelResult::Differs,
            joined([Some(text), left_out(plan), None]),
        )
    };
}

/// What of the file isn't built, or is built differently, if anything.
fn left_out(plan: &ImportPlan) -> Option<String> {
    let changed = plan.left_out.iter().filter(|item| item.changed).count();
    let gone = plan.left_out.len() - changed;
    let things = |many: usize| match many {
        1 => "1 thing in it is".to_string(),
        many => format!("{many} things in it are"),
    };
    let mut said = Vec::new();
    if gone > 0 {
        said.push(format!(
            "It isn't the whole file: {} left out, named in `left_out`.",
            things(gone)
        ));
    }
    if changed > 0 {
        said.push(format!(
            "{} built a little differently to fit in Studio, named in `left_out`.",
            things(changed)
        ));
    }
    if plan.parts().next().is_none() {
        said.push("It has no part, so there is nothing to see.".into());
    }
    (!said.is_empty()).then(|| said.join(" "))
}

fn joined(parts: [Option<String>; 3]) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// The end of a path, which says the most, if all of it is too long for a sentence.
fn end_of(path: &str) -> String {
    let long = path.chars().count().saturating_sub(PATH_CHARS);
    if long == 0 {
        return path.to_string();
    }
    "…".chars().chain(path.chars().skip(long)).collect()
}

fn unknown(plan: &ImportPlan, settled: Settled, error: OperationError, out: &mut ImportOutcome) {
    let next = if settled == Settled::Lost {
        "Studio forgot the import, so nothing can settle it"
    } else {
        "It may still appear. Run asset.check with the same input before anything else"
    };
    let message = format!(
        "The call that adds the model gave no answer to go by, and nobody can say yet whether {:?} is in the place: {} {next}.",
        plan.name,
        sentence(&error.message)
    );
    out.change = Some(ChangeState::Unknown);
    out.report.state = out.change;
    out.report.result = ModelResult::Unknown;
    out.report.summary.clone_from(&message);
    out.errors.push(OperationError {
        message,
        // What is out may still land.
        retriable: false,
        ..error
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_add_can_land_as_long_as_its_server_runs() {
        let (cut_off, after) = (Instant::now(), Duration::from_secs(5));
        let second = Duration::from_secs(1);
        assert_eq!(cant_land_after(None, cut_off, after), None);
        let gone = cut_off + 3 * second;
        assert_eq!(
            cant_land_after(Some(gone), cut_off, after),
            Some(gone + after)
        );
        let long_gone = cut_off.checked_sub(second).unwrap_or(cut_off);
        assert_eq!(
            cant_land_after(Some(long_gone), cut_off, after),
            Some(cut_off + after)
        );
    }
}
