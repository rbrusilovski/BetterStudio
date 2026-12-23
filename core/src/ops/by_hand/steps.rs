//! What a person has to click to import a file, as Roblox describes Studio's importer
//! (<https://create.roblox.com/docs/studio/importer>, read as updated on 2026-12-18). It wasn't seen on
//! a screen: the first real import checks these words (`adapters/studio/tests/LIVE.md`).

use schemars::JsonSchema;
use serde::Serialize;

/// One setting in Studio's import window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Setting {
    /// The heading it is under.
    pub under: &'static str,
    /// Its name.
    pub name: &'static str,
    /// What it has to be.
    pub set_to: &'static str,
    /// Why, where that isn't plain.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub why: &'static str,
}

const fn setting(
    under: &'static str,
    name: &'static str,
    set_to: &'static str,
    why: &'static str,
) -> Setting {
    Setting {
        under,
        name,
        set_to,
        why,
    }
}

const FILE: &str = "File General";
const OBJECT: &str = "Object General";
const SHAPE: &str = "Object Geometry";

/// Every setting for a prop, in the order of the window.
pub const SETTINGS: [Setting; 21] = [
    setting("Top of the window", "Preset", "Studio Default", ""),
    setting(FILE, "Name", "Leave as it is", ""),
    setting(FILE, "Import Only As Model", "On", ""),
    setting(
        FILE,
        "Upload to Roblox",
        "Off",
        "The meshes and pictures are uploaded all the same. This only keeps the whole model from being added to your inventory too.",
    ),
    setting(FILE, "Import as Package", "Off", ""),
    setting(
        FILE,
        "Creator",
        "The account or group that is to own the upload",
        "It can't be changed afterwards.",
    ),
    setting(FILE, "Add to Workspace", "On", ""),
    setting(FILE, "Insert Using Scene Position", "Off", ""),
    setting(FILE, "Keep Zero Influence Bones", "Off", ""),
    setting(FILE, "Set Pivot to Scene Origin", "On", ""),
    setting(
        FILE,
        "Anchored",
        "On",
        "So that it doesn't fall in a playtest.",
    ),
    setting(FILE, "Uses Cage", "Off", ""),
    setting("Rig General", "Rig Type", "No Rig", ""),
    setting("File Transform", "World Forward", "Front", ""),
    setting("File Transform", "World Up", "Top", ""),
    setting(
        "File Geometry",
        "Scale Unit",
        "Studs",
        "With another unit every size is wrong.",
    ),
    setting(
        "File Geometry",
        "Merge Meshes",
        "Off",
        "Merged parts can't be told apart afterwards.",
    ),
    setting("File Geometry", "Invert Negative Faces", "Off", ""),
    setting(OBJECT, "Use Imported Pivot", "On", ""),
    setting(SHAPE, "Make Double Sided", "Off", ""),
    setting(SHAPE, "Ignore Vertex Colors", "Off", ""),
];

/// Where a person sees which account it goes to. BetterStudio can't see it.
pub const ACCOUNT: &str = "The account or group that Studio's import window shows as Creator. \
    It starts as the account that is signed in to Studio, which is shown at the top right of Studio. \
    BetterStudio can't see which one that is.";

/// Every click, in order.
pub fn steps(place: &str, file: &str) -> Vec<String> {
    let open = if cfg!(windows) {
        format!("In the file window, paste this in the box File name and press Open: {file}")
    } else {
        format!(
            "In the file window, press Command+Shift+G, paste this, press Return, then press Open: {file}"
        )
    };
    let steps = [
        format!(
            "In Studio, go to the window with the place {place:?}. Don't start a playtest, open another place or close this one until the check at the end is done."
        ),
        "Look at the top right of Studio: is that the account the model is to belong to? If not, stop here.".into(),
        "Open the File menu and choose Import.".into(),
        open,
        "If Studio shows a list of files, click this file's name in it to see its settings. The list must hold no other file.".into(),
        "Set everything in `settings`, top to bottom. If a setting isn't shown, skip it. If one is shown that isn't in the list, leave it as it is.".into(),
        "Look at Creator once more, and at warnings in the window. If anything looks wrong, close the window: nothing is uploaded yet.".into(),
        "Press Import, once. This uploads, and can't be undone.".into(),
        "Wait until Studio says it is done. If it shows an error, don't press Import again: write down what it says.".into(),
        "Leave the model as it is, and tell your agent that you are done. It runs asset.import_by_hand again with the same input, which checks what arrived.".into(),
    ];
    let numbered = steps.iter().enumerate();
    numbered
        .map(|(at, step)| format!("{}. {step}", at + 1))
        .collect()
}
