//! What a person brought into the place by hand, compared with the file (roadmap 2E). BetterStudio
//! never imports that way itself: Studio's own importer puts the meshes on Roblox, so a person does it.
//!
//! What arrived has to pass two checks. The person imports a copy of the file whose name ends in a tag
//! made for that one import, and gives the model that name in Studio's import window: so a model whose
//! name ends in it, and that is in no other model, is this import and not one that only looks like it.
//! Studio itself would name it after the scene in the file, often `Scene`. And the asset IDs in the place are noted
//! before the person gets the steps, and only a part whose mesh has another one counts afterwards. So
//! nothing that was there before, and no local build, can be taken for it.
//!
//! Studio's importer arranges things its own way: it makes one part for each material, adds models
//! around them, and changes names. So parts are matched by their size and triangles, and by name only
//! where Studio doesn't let the triangles be counted.

use std::collections::BTreeMap;

use betterstudio_model_file::{Bounds, MIN_PART_SIDE, ModelFile, Object, Piece};
use betterstudio_protocol::OperationError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::script::{Stopped, Template};
use super::{CALL_NODES, CALL_SECONDS, READ_TRIES};
use crate::StudioAdapter;
use crate::errors;

/// The most mesh asset IDs a place may have before the import. Our own limit: they are sent with
/// every look.
const MOST_KNOWN: usize = 5000;
/// How far a side may be off: 0.001 studs, and what 32-bit numbers lose on a long one.
const SIDE_OFF: f64 = 0.001;
const SIDE_OFF_PART: f64 = 1e-5;
/// How many differences, and how many notes, an answer names.
const MOST_NAMED: usize = 20;

/// The kinds of picture, in the order of [`Found::pictures`].
const PICTURES: [&str; 4] = ["color", "normal", "roughness", "metalness"];

/// What was in the place before the import.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Before {
    /// The place's name.
    pub place: String,
    /// The asset ID of every mesh there.
    pub ids: Vec<String>,
}

/// What became of an import by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArrivedResult {
    /// Every part of the file is there, and each mesh and picture that was looked for has an asset ID.
    Arrived,
    /// The import isn't in the place. Something else that is new may be.
    NothingArrived,
    /// The import is there, but isn't what is in the file.
    NotThisFile,
    /// Some of the file is there, and the rest isn't.
    PartlyArrived,
    /// It may be this file or another.
    CantTell(Doubt),
}

/// Why nobody can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doubt {
    /// It fits, but its name doesn't end in the tag, or it is in no model.
    NoTag,
    /// It has the tag, but is in another model, which is named here. So its name may be from the file
    /// of another import.
    Inside(String),
    /// It has the tag, but no mesh with a new asset ID: an older model that was renamed, a local one, or
    /// an import whose upload failed.
    NothingNew,
    /// It has the tag and the right sizes, but other names inside, and Studio didn't let the triangles
    /// be counted.
    OtherNames,
    /// It fits, and has meshes that were seen in this import, but another name now. It was never seen
    /// whole under its own, so some of it may be of something else that was in the same model then.
    NeverWhole,
}

/// One part that arrived.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ArrivedPart {
    /// Where it is.
    pub path: String,
    /// The object in the file it was matched with, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// Its size in studs, along its own x, y and z.
    pub size: [f64; 3],
    /// How many triangles its mesh has, if Studio let them be counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    /// Its mesh's asset ID.
    pub mesh_id: String,
    /// Its pictures' asset IDs, by kind: `color`, `normal`, `roughness`, `metalness`.
    pub picture_ids: BTreeMap<String, String>,
}

/// What is missing or wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ArrivedDifference {
    /// `missing`, `unexpected`, `picture_missing`, `no_asset_id` or `not_new`.
    pub what: String,
    /// The object in the file, or the part in Studio.
    pub name: String,
    /// More about it.
    pub detail: String,
}

/// What of the file arrived.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Arrival {
    /// What became of it. An answer says so in its own words.
    #[serde(skip)]
    pub result: ArrivedResult,
    /// Whether the model below is this import, by its tag or because it was seen before.
    #[serde(skip)]
    pub is_ours: bool,
    /// The model it is in. None when nothing arrived, or it is in no model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// How many parts the file makes: one for each material of each object.
    pub parts_in_file: usize,
    /// How many of them were found.
    pub parts_matched: usize,
    /// Every new part in that model.
    pub parts: Vec<ArrivedPart>,
    /// What is missing or wrong: the first 20.
    pub differences: Vec<ArrivedDifference>,
    /// What Studio arranged differently from the file, which is no fault: the first 20.
    pub arranged_differently: Vec<String>,
    /// Other new models in the place, which aren't the one above.
    pub also_there: Vec<String>,
    /// Whether one of those is this import too, with meshes of its own, so that it seems to have been
    /// done more than once.
    pub twice: bool,
    /// How many of the parts aren't anchored. The file doesn't say it, so it is no difference.
    #[serde(skip)]
    pub not_anchored: usize,
    /// Whether this import isn't known, and more than one model without its tag could be it.
    #[serde(skip)]
    pub several_fit: bool,
}

/// A part the file makes: one material's share of an object.
#[derive(Debug)]
struct Wanted<'a> {
    object: &'a str,
    /// The object, its mesh and its material, as [`plain`] has them.
    names: Vec<String>,
    /// Along the object's own axes. None if those aren't at right angles.
    size: Option<[f64; 3]>,
    /// The box around it, along the scene's axes.
    around: [f64; 3],
    triangles: usize,
    /// Whether its material has a color picture, a normal one, and one for roughness and metalness.
    pictures: [bool; 3],
}

/// A part in the place, as `import_arrived.luau` gives it.
#[derive(Debug, Clone, Deserialize)]
struct Found {
    name: String,
    path: String,
    /// The names of what it is in, from the inside out, up to the outermost model.
    above: Vec<String>,
    /// The outermost model it is in, counted from 1.
    model: Option<usize>,
    size: [f64; 3],
    mesh_id: String,
    triangles: Option<usize>,
    anchored: bool,
    /// "" for none.
    pictures: [String; 4],
}

#[derive(Debug, Clone, Deserialize)]
struct FoundModel {
    name: String,
    path: String,
    has_tag: bool,
    /// The outermost model that it is in, if it has the tag and is in one.
    inside: Option<String>,
    without_id: usize,
    first_without_id: Vec<String>,
    /// How many of its meshes were in the place before.
    not_new: usize,
}

/// The import to look for.
#[derive(Debug, Clone, Copy)]
pub struct Sought<'a> {
    /// The mark that [`StudioAdapter::before_import`] left.
    pub mark: &'a str,
    /// What it found.
    pub known: &'a [String],
    /// The copy's name without `.glb`, which ends in a [`tag`].
    pub name: &'a str,
    /// The asset IDs of its meshes, if it was seen before. It is known by them once it was renamed.
    pub seen: &'a [String],
    /// Whether it was ever found whole. Then `seen` has only meshes that are in the file.
    pub seen_whole: bool,
    /// What is in it.
    pub file: &'a ModelFile,
}

/// What every tag starts with.
const TAG: &str = "-bs";
/// How many letters and digits follow.
const TAG_LETTERS: usize = 8;

/// The tag for one import, for the end of its copy's name: `id` is eight hexadecimal letters that no
/// other import has.
pub fn tag(id: &str) -> String {
    format!("{TAG}{id}")
}

/// The letters of the last tag in a name, whichever import it is of. A file's own name can hold the tag
/// of another one, so an earlier tag says nothing.
fn last_tag(name: &str) -> Option<&str> {
    let ids = name.match_indices(TAG).filter_map(|(at, _)| {
        let id = name[at + TAG.len()..].get(..TAG_LETTERS)?;
        id.bytes().all(|b| b.is_ascii_hexdigit()).then_some(id)
    });
    ids.last()
}

#[derive(Debug, Deserialize)]
struct Page {
    total: usize,
    shape: u64,
    models: Vec<FoundModel>,
    parts: Vec<Found>,
}

/// Why a file can't be brought in this way, if it can't.
pub fn cant_import(file: &ModelFile) -> Option<&'static str> {
    if file.objects.iter().any(|object| object.on_bones) {
        Some("it has a mesh on bones (a rig), and this is only for props")
    } else if wanted(file).is_empty() {
        Some("it has no mesh to import")
    } else {
        None
    }
}

impl StudioAdapter {
    /// Notes which meshes are in the place before a person imports something, under `mark`. The mark
    /// stays in Studio's memory until the place is closed.
    pub async fn before_import(
        &self,
        studio_id: &str,
        mark: &str,
    ) -> Result<Before, OperationError> {
        let params = json!({ "mark": mark, "most": MOST_KNOWN });
        self.look_for_arrival(studio_id, params).await
    }

    /// Looks for what a person imported since [`StudioAdapter::before_import`], and compares it with
    /// the file.
    pub async fn arrived(
        &self,
        studio_id: &str,
        sought: Sought<'_>,
    ) -> Result<Arrival, OperationError> {
        let tag = &sought.name[sought.name.rfind(TAG).unwrap_or(0)..];
        'again: for _ in 0..READ_TRIES {
            let mut parts: Vec<Found> = Vec::new();
            let mut first = None;
            loop {
                let params = json!({
                    "mark": sought.mark, "known": sought.known, "tag": tag, "from": parts.len(),
                    "page": CALL_NODES, "seconds": CALL_SECONDS,
                });
                let page: Page = self.look_for_arrival(studio_id, params).await?;
                let seen = (page.total, page.shape);
                if *first.get_or_insert(seen) != seen {
                    continue 'again;
                }
                let none = page.parts.is_empty();
                parts.extend(page.parts);
                if parts.len() >= page.total || none {
                    return Ok(compare(sought, &page.models, &parts));
                }
            }
        }
        Err(errors::model_keeps_changing(studio_id))
    }

    async fn look_for_arrival<T: for<'a> Deserialize<'a>>(
        &self,
        studio_id: &str,
        params: Value,
    ) -> Result<T, OperationError> {
        self.check_tools(crate::contract::Feature::AssetImport)
            .await?;
        self.check_place(studio_id, "").await?;
        let answer = self
            .import_call(studio_id, "", Template::Arrived, params, "")
            .await
            .map_err(Stopped::error)?;
        T::deserialize(&answer)
            .map_err(|e| errors::template_reply_unreadable(&e.to_string(), &answer.to_string()))
    }
}

/// Every part the file makes.
fn wanted(file: &ModelFile) -> Vec<Wanted<'_>> {
    let mut all = Vec::new();
    for object in &file.objects {
        let Some(mesh) = object.mesh.map(|mesh| &file.meshes[mesh]) else {
            continue;
        };
        for piece in &mesh.pieces {
            let Some((size, around)) = sides(object, piece) else {
                continue;
            };
            let material = piece.material.map(|at| &file.materials[at]);
            let names = [
                Some(&object.name),
                Some(&mesh.name),
                material.map(|m| &m.name),
            ];
            all.push(Wanted {
                object: &object.name,
                names: names
                    .into_iter()
                    .flatten()
                    .map(|name| plain(name))
                    .collect(),
                size: (!object.sheared).then_some(size),
                around,
                triangles: piece.triangles.len(),
                pictures: material.map_or([false; 3], |m| {
                    [m.color_image, m.normal_image, m.metallic_roughness_image]
                        .map(|image| image.is_some())
                }),
            });
        }
    }
    all
}

/// How long a piece of an object is along the object's own axes, and along the scene's. None if it has
/// no triangles.
fn sides(object: &Object, piece: &Piece) -> Option<([f64; 3], [f64; 3])> {
    if piece.triangles.is_empty() {
        return None;
    }
    let world = &object.world;
    let points = || piece.positions.iter().map(|p| p.map(f64::from));
    let own = around(points());
    let placed =
        around(points().map(|p| {
            [0, 1, 2].map(|r| (0..3).map(|c| world[r][c] * p[c]).sum::<f64>() + world[r][3])
        }));
    let long = |b: &Bounds, i: usize| b.max[i] - b.min[i];
    let scale = |c: usize| (0..3).map(|r| world[r][c].powi(2)).sum::<f64>().sqrt();
    Some((
        [0, 1, 2].map(|i| (long(&own, i) * scale(i)).max(MIN_PART_SIDE)),
        [0, 1, 2].map(|i| long(&placed, i).max(MIN_PART_SIDE)),
    ))
}

fn around(points: impl Iterator<Item = [f64; 3]>) -> Bounds {
    let none = Bounds {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };
    points.fold(none, |b, p| Bounds {
        min: [0, 1, 2].map(|i| b.min[i].min(p[i])),
        max: [0, 1, 2].map(|i| b.max[i].max(p[i])),
    })
}

/// A name without what an importer may change: capitals, spaces and signs.
fn plain(name: &str) -> String {
    let kept = name.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

/// How a part's size fits what the file makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SizeFit {
    Same,
    /// Its axes lie another way.
    Turned,
    No,
}

fn same_sides(a: [f64; 3], b: [f64; 3]) -> bool {
    let near = |i: usize| (a[i] - b[i]).abs() <= SIDE_OFF + SIDE_OFF_PART * a[i].abs();
    (0..3).all(near)
}

fn sorted(mut sides: [f64; 3]) -> [f64; 3] {
    sides.sort_by(f64::total_cmp);
    sides
}

fn size_fit(wanted: &Wanted<'_>, found: [f64; 3]) -> SizeFit {
    if wanted.size.is_some_and(|size| same_sides(size, found)) {
        return SizeFit::Same;
    }
    let turned = |size: [f64; 3]| same_sides(sorted(size), sorted(found));
    match turned(wanted.around) || wanted.size.is_some_and(turned) {
        true => SizeFit::Turned,
        false => SizeFit::No,
    }
}

/// What [`name_fit`] gives when no name fits.
const NO_NAME: u8 = 3;

/// How a part's names fit: its own and those of what it is in. 0 is the object's own name, 1 the start
/// of one, 2 the mesh's or the material's.
fn name_fit(wanted: &Wanted<'_>, names: &[String]) -> u8 {
    let starts = |w: &String| !w.is_empty() && names.iter().any(|name| name.starts_with(w));
    match wanted.names.iter().position(starts) {
        Some(0) if names.contains(&wanted.names[0]) => 0,
        Some(0) => 1,
        Some(_) => 2,
        None => NO_NAME,
    }
}

/// How a part's pictures fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PictureFit {
    Same,
    /// It has more than the file gives it.
    Enough,
    Missing,
}

/// Whether a part has a color picture, a normal one, and one for roughness or metalness.
fn pictures_of(part: &Found) -> [bool; 3] {
    let [color, normal, roughness, metalness] = part.pictures.each_ref().map(|id| !id.is_empty());
    [color, normal, roughness || metalness]
}

fn picture_fit(wanted: &Wanted<'_>, part: &Found) -> PictureFit {
    let there = pictures_of(part);
    if there == wanted.pictures {
        PictureFit::Same
    } else if (0..3).all(|kind| there[kind] || !wanted.pictures[kind]) {
        PictureFit::Enough
    } else {
        PictureFit::Missing
    }
}

/// The new parts of one model, matched with the file.
struct Matched {
    result: ArrivedResult,
    /// Which part each wanted one is, as a position in `parts`.
    of: Vec<Option<usize>>,
    differences: Vec<ArrivedDifference>,
}

/// `by_mesh` says that the parts are known by their asset IDs, wherever they are now. Then what else is
/// in `model` isn't about them, and a copy of one is no part too many. A part for which `is_foreign`
/// says yes is of another import, so it matches nothing.
fn match_up(
    wanted: &[Wanted<'_>],
    parts: &[&Found],
    model: Option<&FoundModel>,
    by_mesh: bool,
    is_foreign: impl Fn(&Found) -> bool,
) -> Matched {
    let model = model.filter(|_| !by_mesh);
    let names: Vec<Vec<String>> = (parts.iter())
        .map(|part| {
            let all = std::iter::once(&part.name).chain(&part.above);
            all.map(|name| plain(name)).collect()
        })
        .collect();
    let mut of = vec![None; wanted.len()];
    let mut taken = vec![false; parts.len()];
    // Longer names go first, so that `Crate` doesn't take what `Crate lid` needs.
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by_key(|at| std::cmp::Reverse(wanted[*at].names[0].len()));
    // Parts that are alike but for their pictures are told apart by those. So the order in which Studio
    // lists them makes no difference.
    for (pictures, pass) in [PictureFit::Same, PictureFit::Enough, PictureFit::Missing]
        .into_iter()
        .flat_map(|fit| (0..=NO_NAME).map(move |pass| (fit, pass)))
    {
        for &at in &order {
            if of[at].is_some() {
                continue;
            }
            let fits = |i: &usize| {
                let (want, part) = (&wanted[at], parts[*i]);
                !taken[*i]
                    && !is_foreign(part)
                    && picture_fit(want, part) == pictures
                    && name_fit(want, &names[*i]) == pass
                    && size_fit(want, part.size) != SizeFit::No
                    // Without a count, the name has to say it.
                    && part.triangles.map_or(pass < NO_NAME, |count| count == want.triangles)
            };
            of[at] = (0..parts.len()).find(fits);
            if let Some(i) = of[at] {
                taken[i] = true;
            }
        }
    }
    let mut differences = Vec::new();
    let studs = |s: [f64; 3]| format!("{:.3} x {:.3} x {:.3} studs", s[0], s[1], s[2]);
    for (want, _) in wanted.iter().zip(&of).filter(|(_, i)| i.is_none()) {
        differences.push(ArrivedDifference {
            what: "missing".into(),
            name: want.object.into(),
            detail: format!(
                "a part of {} with {} triangles",
                studs(want.size.unwrap_or(want.around)),
                want.triangles
            ),
        });
    }
    let is_copy = |part: &Found| {
        let mut matched = of.iter().flatten().map(|i| parts[*i]);
        by_mesh && matched.any(|one| one.mesh_id == part.mesh_id)
    };
    let extra: Vec<&&Found> = (parts.iter().zip(&taken))
        .filter(|(part, taken)| !**taken && !is_copy(part))
        .map(|(part, _)| part)
        .collect();
    let mut could_be = !extra.is_empty() && parts.len() <= wanted.len();
    for part in &extra {
        could_be &= part.triangles.is_none()
            && !is_foreign(part)
            && (wanted.iter()).any(|want| size_fit(want, part.size) != SizeFit::No);
        let triangles = part.triangles.map_or("unknown".into(), |n| n.to_string());
        differences.push(ArrivedDifference {
            what: "unexpected".into(),
            name: part.path.clone(),
            detail: format!("{} with {triangles} triangles", studs(part.size)),
        });
    }
    for (want, i) in wanted.iter().zip(&of) {
        let Some(part) = i.map(|i| parts[i]) else {
            continue;
        };
        let kinds = ["color", "normal", "roughness or metalness"];
        let there = pictures_of(part);
        for (kind, name) in kinds.iter().enumerate() {
            if want.pictures[kind] && !there[kind] {
                differences.push(ArrivedDifference {
                    what: "picture_missing".into(),
                    name: part.path.clone(),
                    detail: format!("the file gives it a {name} picture"),
                });
            }
        }
    }
    for name in model.iter().flat_map(|model| &model.first_without_id) {
        differences.push(ArrivedDifference {
            what: "no_asset_id".into(),
            name: name.clone(),
            detail: "its mesh has no asset ID, so it was made here or its upload failed".into(),
        });
    }
    if let Some(model) = model.filter(|model| model.not_new > 0) {
        differences.push(ArrivedDifference {
            what: "not_new".into(),
            name: model.path.clone(),
            detail: format!(
                "{} of its meshes were in the place before the steps were given, so they don't count",
                model.not_new
            ),
        });
    }
    let result = if could_be {
        ArrivedResult::CantTell(Doubt::OtherNames)
    } else if !extra.is_empty() {
        ArrivedResult::NotThisFile
    } else if differences.is_empty() {
        ArrivedResult::Arrived
    } else {
        ArrivedResult::PartlyArrived
    };
    Matched {
        result,
        of,
        differences,
    }
}

/// The new parts of one model, or those in none.
struct Group<'a> {
    model: Option<&'a FoundModel>,
    parts: Vec<&'a Found>,
    /// Whether it is the import that is looked for.
    is_ours: bool,
    /// Whether it is known by its meshes only, because it was renamed or put in another model.
    by_mesh: bool,
}

impl Group<'_> {
    fn has_tag(&self) -> bool {
        self.model.is_some_and(|model| model.has_tag)
    }

    fn mesh_ids(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map(|part| part.mesh_id.as_str())
    }

    /// Why nobody can tell whether it is the import, if it isn't known to be.
    fn doubt(&self) -> Doubt {
        match self.model {
            Some(model) if model.has_tag => match &model.inside {
                Some(outer) => Doubt::Inside(outer.clone()),
                None => Doubt::NothingNew,
            },
            _ => Doubt::NoTag,
        }
    }

    fn line(&self) -> String {
        match self.model {
            Some(model) => format!("{} ({} new parts)", model.path, self.parts.len()),
            None => format!("{} new parts in no model", self.parts.len()),
        }
    }
}

fn compare(sought: Sought<'_>, models: &[FoundModel], found: &[Found]) -> Arrival {
    let wanted = wanted(sought.file);
    let mut arrival = Arrival {
        result: ArrivedResult::NothingArrived,
        is_ours: false,
        path: None,
        parts_in_file: wanted.len(),
        parts_matched: 0,
        parts: Vec::new(),
        differences: Vec::new(),
        arranged_differently: Vec::new(),
        also_there: Vec::new(),
        twice: false,
        not_anchored: 0,
        several_fit: false,
    };
    // Another import, which someone put in this one's model, isn't a part of it. But the file itself can
    // have an object with such a name.
    let own_tag = last_tag(sought.name);
    let is_foreign = |name: &str| {
        last_tag(name).is_some_and(|tag| {
            let is_same = |other: &str| other.eq_ignore_ascii_case(tag);
            let mut objects = sought.file.objects.iter();
            !own_tag.is_some_and(is_same)
                && !objects.any(|object| last_tag(&object.name).is_some_and(is_same))
        })
    };
    let in_another = |part: &Found| {
        let model = part.model.and_then(|at| models.get(at - 1));
        let around = model.map(|model| &model.name);
        part.above.iter().chain(around).any(|name| is_foreign(name))
    };
    let is_ours = |model: &FoundModel| model.has_tag && model.inside.is_none();
    let is_named = found.iter().any(|part| {
        let model = part.model.and_then(|at| models.get(at - 1));
        model.is_some_and(is_ours)
    });
    let mut groups: Vec<Group<'_>> = (models.iter().map(Some).chain([None]))
        .enumerate()
        .map(|(at, model)| {
            let is_in = |part: &&Found| part.model.unwrap_or(models.len() + 1) == at + 1;
            let mut parts: Vec<&Found> = found.iter().filter(is_in).collect();
            // Studio may give two imports that look alike the same asset ID. So what is under another
            // import's name is never known by its meshes.
            let was_seen = |part: &&Found| sought.seen.contains(&part.mesh_id) && !in_another(part);
            let has_tag = model.is_some_and(is_ours);
            // Until it was seen whole, its name says more than its meshes.
            let by_mesh =
                !has_tag && (sought.seen_whole || !is_named) && parts.iter().any(was_seen);
            if by_mesh {
                // Whatever else is in that model now isn't about this import.
                parts.retain(was_seen);
            }
            Group {
                model,
                is_ours: by_mesh || (has_tag && !parts.is_empty()),
                parts,
                by_mesh,
            }
        })
        .filter(|group| group.has_tag() || !group.parts.is_empty())
        .collect();

    // The first of the best, among those that are this import. If none is, and none ever was, one that
    // could be: rather one with the tag than one that only fits.
    arrival.is_ours = groups.iter().any(|group| group.is_ours);
    let was_seen = !sought.seen.is_empty();
    let all: Vec<Option<Matched>> = (groups.iter())
        .map(|group| {
            let compared = || {
                let (model, by_mesh) = (group.model, group.by_mesh);
                let mut matched = match_up(&wanted, &group.parts, model, by_mesh, in_another);
                let is_whole = matched.result == ArrivedResult::Arrived;
                if by_mesh && !sought.seen_whole && is_whole {
                    let outer = model.filter(|model| model.has_tag);
                    let outer = outer.and_then(|model| model.inside.clone());
                    let doubt = outer.map_or(Doubt::NeverWhole, Doubt::Inside);
                    matched.result = ArrivedResult::CantTell(doubt);
                }
                matched
            };
            if arrival.is_ours || was_seen {
                return group.is_ours.then(compared);
            }
            if group.has_tag() {
                return Some(compared());
            }
            if group.model.is_some_and(|model| is_foreign(&model.name)) {
                return None;
            }
            let fits = |matched: &Matched| {
                matches!(
                    matched.result,
                    ArrivedResult::Arrived | ArrivedResult::CantTell(_)
                )
            };
            Some(compared()).filter(fits)
        })
        .collect();
    let is_whole = |at: usize| {
        let matched = all[at].as_ref();
        matched.is_some_and(|matched| matched.result == ArrivedResult::Arrived)
    };
    let rank = |at: &usize| {
        let matched = all[*at].as_ref()?;
        let count = matched.of.iter().flatten().count();
        // Its name says more than its meshes, which another import could share.
        Some((groups[*at].has_tag(), is_whole(*at), count))
    };
    let best = (0..all.len()).rev().max_by_key(rank);
    let best = best.filter(|at| all[*at].is_some());
    arrival.twice = best.is_some_and(|best| {
        let is_another = |at: usize| {
            // One made by copying the model in Studio has the same meshes, and was never uploaded.
            let mut ids = groups[at].mesh_ids();
            !ids.any(|id| groups[best].mesh_ids().any(|own| own == id))
                && ((is_whole(at) && is_whole(best))
                    || (groups[at].has_tag() && groups[best].has_tag()))
        };
        let mut others = (0..all.len()).filter(|at| *at != best && groups[*at].is_ours);
        arrival.is_ours && others.any(is_another)
    });
    let mut could_be = (0..all.len()).filter(|at| all[*at].is_some() && !groups[*at].has_tag());
    arrival.several_fit = !arrival.is_ours && could_be.nth(1).is_some();
    arrival.also_there = (groups.iter().enumerate())
        .filter(|(at, _)| Some(*at) != best)
        .map(|(_, group)| group.line())
        .collect();
    cut(&mut arrival.also_there, |more| format!("and {more} more"));
    let Some(best) = best else {
        return arrival;
    };
    let group = groups.swap_remove(best);
    let mut all = all;
    let matched = all.swap_remove(best).expect("the best was compared");
    arrival.result = match arrival.is_ours {
        true => matched.result.clone(),
        false => ArrivedResult::CantTell(group.doubt()),
    };
    let Group { model, parts, .. } = group;
    arrival.path = model.map(|model| model.path.clone());
    arrival.parts_matched = matched.of.iter().flatten().count();
    let renamed = model
        .filter(|model| model.name != sought.name)
        .map(|model| {
            format!(
                "The file is {:?}, and the model is named {:?}",
                sought.name, model.name
            )
        });
    arrival.arranged_differently = renamed
        .into_iter()
        .chain(arranged(&wanted, &matched, &parts))
        .collect();
    cut(&mut arrival.arranged_differently, |more| {
        format!("And {more} more like these")
    });
    arrival.not_anchored = parts.iter().filter(|part| !part.anchored).count();
    let without_id = model.map_or(0, |m| m.without_id - m.first_without_id.len());
    let more = matched.differences.len().saturating_sub(MOST_NAMED) + without_id;
    arrival.differences = matched.differences;
    arrival.differences.truncate(MOST_NAMED);
    if more > 0 {
        arrival.differences.push(ArrivedDifference {
            what: "more".into(),
            name: String::new(),
            detail: format!("{more} more"),
        });
    }
    arrival.parts = (parts.iter().enumerate())
        .map(|(i, part)| {
            let want = matched.of.iter().position(|found| *found == Some(i));
            let ids = PICTURES.iter().zip(&part.pictures);
            ArrivedPart {
                path: part.path.clone(),
                object: want.map(|at| wanted[at].object.into()),
                size: part.size,
                triangles: part.triangles,
                mesh_id: part.mesh_id.clone(),
                picture_ids: ids
                    .filter(|(_, id)| !id.is_empty())
                    .map(|(kind, id)| (kind.to_string(), id.clone()))
                    .collect(),
            }
        })
        .collect();
    arrival
}

/// What isn't as in the file but is no fault.
fn arranged(wanted: &[Wanted<'_>], matched: &Matched, parts: &[&Found]) -> Vec<String> {
    let mut notes = Vec::new();
    for (want, i) in wanted.iter().zip(&matched.of) {
        let Some(part) = i.map(|i| parts[i]) else {
            continue;
        };
        if part.name != want.object {
            notes.push(format!(
                "{:?} in the file is the part {:?}",
                want.object, part.path
            ));
        }
        if size_fit(want, part.size) == SizeFit::Turned {
            notes.push(format!(
                "The axes of {:?} lie another way than in the file",
                part.path
            ));
        }
        if part.triangles.is_none() {
            notes.push(format!(
                "Studio didn't let the triangles of {:?} be counted, so it was matched by name and size",
                part.path
            ));
        }
    }
    notes
}

/// Keeps the first of a long list, and says how many there were more.
fn cut(list: &mut Vec<String>, say: impl Fn(usize) -> String) {
    let more = list.len().saturating_sub(MOST_NAMED);
    if more > 0 {
        list.truncate(MOST_NAMED);
        list.push(say(more));
    }
}
