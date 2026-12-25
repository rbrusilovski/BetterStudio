//! What a person has to click to import a file. The names are those of Studio 0.751.0.7511598 on macOS,
//! where the steps were followed up to "press Import" on 2026-12-23
//! (`docs/survey/2E-local-build/import-window.md`). Some words were changed because of that. On
//! 2026-12-24 all of them were done once on a Mac, and the file arrived whole: an agent opened the file
//! and set the settings, because the person asked it to, and the person did check 2 and pressed Import.
//! Newer than that run: the first two sentences of step 1, what steps 5, 6 and 8 say about the button
//! Import and how to close its window, "more than this one file" in step 6, the values and taking back
//! the screen in step 8, and that steps 8 and 9 are for the person alone. No person has followed steps 4
//! to 8 alone, and nobody has done any of them on Windows (`adapters/studio/tests/LIVE.md`).

use std::borrow::Cow;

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
    pub set_to: Cow<'static, str>,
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
        set_to: Cow::Borrowed(set_to),
        why,
    }
}

const FILE: &str = "File General";
const OBJECT: &str = "Object General";
const SHAPE: &str = "Object Geometry";

/// Every setting for a prop that `model` is to be the name of, in the order of the window.
pub fn settings(model: &str) -> Vec<Setting> {
    let mut all = SETTINGS.to_vec();
    let name = all.iter_mut().find(|setting| setting.name == NAME);
    name.expect("it is in the list").set_to = Cow::Owned(model.into());
    all
}

const NAME: &str = "Name";

const SETTINGS: [Setting; 22] = [
    setting(
        "Top of the window",
        "Preset",
        "Studio Default",
        "It gets a * once you change a setting. That is right.",
    ),
    setting(
        FILE,
        NAME,
        "",
        "Studio fills in the name of the scene in the file, often Scene. Clear it with the delete key, then put this one in, exactly. It must be the file's name that your own terminal showed, without .glb. The check afterwards knows the model only by it.",
    ),
    setting(FILE, "Import Only as a Model", "On", ""),
    setting(
        FILE,
        "Upload to Roblox",
        "Off",
        "It starts on. Off, the meshes and pictures are uploaded all the same. This only keeps the whole model from being added to your inventory too.",
    ),
    setting(
        FILE,
        "Import as Package",
        "Off",
        "It goes away once Upload to Roblox is off, and everything below it moves up. So look again before the next click.",
    ),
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
        "It starts off, and then the prop falls in a playtest. Turned on here, it is on for every mesh too.",
    ),
    setting(FILE, "Uses Cages", "Off", ""),
    setting("Rig General", "Rig Type", "No Rig", ""),
    setting("File Transform", "World Forward", "Front", ""),
    setting("File Transform", "World Up", "Top", ""),
    setting(
        "File Geometry",
        "Scale Unit",
        "Stud",
        "With another unit every size is wrong.",
    ),
    setting(
        "File Geometry",
        "Scale Factor",
        "1",
        "With another number every size is wrong.",
    ),
    setting(
        "File Geometry",
        "Merge Meshes",
        "Off",
        "Merged parts can't be told apart afterwards.",
    ),
    setting("File Geometry", "Invert Negative Faces", "Off", ""),
    setting(OBJECT, "Use Imported Pivot", "On", ""),
    setting(SHAPE, "Make Double-Sided", "Off", ""),
    setting(SHAPE, "Ignore Vertex Colors", "Off", ""),
];

/// Where a person finds the checks to do before Import, without asking an agent.
pub const GUIDE: &str =
    "https://github.com/rbrusilovski/BetterStudio/blob/main/docs/upload-by-hand.md";

/// Where a person sees which account it goes to. BetterStudio can't see it.
pub const ACCOUNT: &str = "The account or group that Studio's import window shows as Creator. \
    It starts as the account that is signed in to Studio, which is shown at the top right of Studio. \
    BetterStudio can't see which one that is.";

/// Every click, in order, for the copy at `file`, whose checksum is `sha256`. `model` is to be its name.
pub fn steps(place: &str, file: &str, sha256: &str, model: &str) -> Vec<String> {
    let open = if cfg!(windows) {
        "In the file window, paste it in the box File name and press Open."
    } else {
        "In the file window, press Command+Shift+G, paste it, press Return, then press Open."
    };
    let steps = [
        format!(
            "There are 11 steps, and you may get a few at a time. Studio's import window, which the settings are for, opens only at step 5. You typed a number in your own terminal to say yes to this file, and the SHA-256 shown there began with {}. If you didn't, or it was another, stop here. Now do check 1 under \"Before you press Import\" on this page, whose address your own terminal showed too: {GUIDE}",
            &sha256[..12]
        ),
        format!(
            "In Studio, go to the window with the place {place:?}. Don't start a playtest, open another place or close this one until the check at the end is done."
        ),
        "Look at the top right of Studio: is that the account the model is to belong to? If not, stop here.".into(),
        "Open the File menu and choose Import.".into(),
        format!(
            "Copy the path that your own terminal showed after you typed the number, not one from your agent. It must be the same as the path at the end of this step, or stop here. {open} The window that opens then has a button Import, which uploads: leave it alone until step 9. If that terminal is gone and you haven't pressed Import yet, stop here too, run `betterstudio asset approve-upload` again, and ask your agent for new steps. The path: {file}"
        ),
        "Studio shows a window named Import Preview, with the settings, and a panel named Import Queue. To close that window, use the button in its top corner, never the ones at the bottom: Import is one of them. If the panel holds more than this one file, close the window, clear the panel and go back to step 4. To clear it, click the broom icon at its top left, which says \"Clear queue\" when the pointer rests on it. If the panel isn't empty then, stop here. If there is no window with settings, click this file's name in the panel. Never press Start Import in the panel.".into(),
        "Some headings are folded shut at first, such as Rig General, File Transform, File Geometry and Object Geometry, and so are lines in the list of meshes next to them. Open them all. Then set everything in `settings`, top to bottom. Studio usually starts with three of them wrong: Name, Upload to Roblox and Anchored. Those under Object General and Object Geometry show when you click a mesh in the list. Skip a setting only if it still isn't there with every heading open. If one is shown that isn't in `settings`, such as the name of a mesh, leave it as it is.".into(),
        format!(
            "Do this step yourself. If your agent did the ones before it, first take back the control of your screen. In Import Preview, click the top line of the list of meshes. Name has to be {model:?}, without the quotes, as your own terminal showed it. Upload to Roblox has to be off, Anchored on, and Creator the account or group that is to own the upload. Look for warnings in the window. Then do check 2 on the page from step 1: the panel holds only this file, the end of its File Path is right, and so is the preview. If anything looks wrong, close the window and clear the panel as in step 6, and stop here: nothing is uploaded yet. Don't press Import before you have read steps 9 to 11."
        ),
        "In the window Import Preview, press Import yourself, once. This uploads, and can't be undone.".into(),
        "Wait until Studio says it is done. If it shows an error, don't press Import again: write down what it says. If the file is still in the panel, don't press Start Import there.".into(),
        "Leave the model and its name as they are, and tell your agent that you are done. It runs asset.import_by_hand again with the same input, which checks what arrived.".into(),
    ];
    let numbered = steps.iter().enumerate();
    numbered
        .map(|(at, step)| format!("{}. {step}", at + 1))
        .collect()
}
