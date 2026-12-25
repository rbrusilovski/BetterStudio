//! Names that Studio takes and Roblox's reference doesn't have.
//!
//! BetterStudio tried these in real Studio itself (0.751, 2026-12-24), first with its own tools and
//! then in a server script, a client script and a module that each of them asks for. All it did was
//! look the names up.
//!
//! **Today's name with a small first letter works**, such as `part.brickColor`, for a member of a
//! class. That was so for every one of about 3,700 that could be tried. Never for a property that is
//! `NotScriptable`, and one that is closed to a script by a capability is closed by its old name too.
//! Such a name in small letters only, as `findfirstchild`, doesn't work.
//! What else there is stands in the lists here.

/// Classes of which there was no object to try an old name on. A class that Roblox adds later isn't
/// here, so its names count as tried: add it when the pinned commits move.
const NOT_TRIED: &[&str] = &[
    "AnimationTrack",
    "AssetDeliveryProxy",
    "AssetPatchSettings",
    "BaseCoreGuiConfiguration",
    "BubbleChatConfiguration",
    "Capture",
    "CapturesViewConfiguration",
    "ChannelTabsConfiguration",
    "ChatInputBarConfiguration",
    "ChatWindowConfiguration",
    "ChatWindowMessageProperties",
    "ConfigService",
    "ConfigSnapshot",
    "CoreGui",
    "CoreGuiConfiguration",
    "CustomLog",
    "DataStore",
    "DataStoreInfo",
    "DataStoreKey",
    "DataStoreKeyInfo",
    "DataStoreKeyPages",
    "DataStoreListingPages",
    "DataStoreObjectVersionInfo",
    "DockWidgetPluginGui",
    "DraggerService",
    "EditableImage",
    "EditableMesh",
    "GeometryService",
    "GlobalDataStore",
    "GlobalSettings",
    "IncrementalPatchBuilder",
    "InputObject",
    "IntegrityService",
    "Logger",
    "MLService",
    "MLSession",
    "MatchmakingService",
    "MemoryStoreHashMap",
    "MemoryStoreQueue",
    "MemoryStoreSortedMap",
    "MessagingService",
    "NetworkMarker",
    "NetworkReplicator",
    "NetworkServer",
    "NetworkSettings",
    "OpenCloudApiV1",
    "OpenCloudService",
    "OrderedDataStore",
    "PackageLink",
    "Pages",
    "PlaceSettings",
    "PlayerListConfiguration",
    "PlayerViewService",
    "SceneAnalysisService",
    "ScreenshotHud",
    "SelfViewConfiguration",
    "TaskScheduler",
    "TeleportAsyncResult",
    "TestCase",
    "TestExecutionContext",
    "TestFailure",
    "TestResult",
    "TestRunResult",
    "TestSuite",
    "TextChatMessage",
    "TextFilterResult",
    "TextFilterTranslatedResult",
    "TextSource",
    "Translator",
    "UserGameSettings",
    "UserSettings",
    "VideoCapture",
    "VideoSampler",
    "VirtualInput",
    "WebStreamClient",
];

/// Old names of items: the enum, the old name and today's.
const OLD_ITEMS: &[(&str, &str, &str)] = &[
    ("AccessoryType", "TeeShirt", "TShirt"),
    ("AssetType", "TeeShirtAccessory", "TShirtAccessory"),
    ("AssetType", "TeeShirt", "TShirt"),
    ("AvatarAssetType", "TeeShirtAccessory", "TShirtAccessory"),
    ("Axis", "Back", "Z"),
    ("Axis", "Bottom", "Y"),
    ("Axis", "Front", "Z"),
    ("Axis", "Left", "X"),
    ("Axis", "Right", "X"),
    ("Axis", "Top", "Y"),
    ("ContextActionPriority", "Default", "Medium"),
    ("DomainType", "EXPERIENCE", "Experience"),
    ("DomainType", "OAUTH", "OAuth"),
    ("FluidForces", "Enabled", "Experimental"),
    ("FormFactor", "Block", "Brick"),
    ("InputType", "Action2", "NoInput"),
    ("InputType", "Action3", "NoInput"),
    ("InputType", "Action4", "NoInput"),
    ("KeyCode", "Touch", "TouchPosition"),
    ("KeyCode", "Unknown", "None"),
    ("Material", "Aluminum", "Foil"),
    ("RaycastFilterType", "Blacklist", "Exclude"),
    ("RaycastFilterType", "Whitelist", "Include"),
    ("SurfaceType", "Bumps", "Glue"),
    ("SurfaceType", "Spawn", "Smooth"),
];

/// Old names of members: the type, the old name and today's.
const OLD_MEMBERS: &[(&str, &str, &str)] = &[
    ("RBXScriptConnection", "connected", "Connected"),
    ("RBXScriptConnection", "disconnect", "Disconnect"),
    ("RBXScriptSignal", "connect", "Connect"),
    ("RBXScriptSignal", "connectParallel", "ConnectParallel"),
    ("RBXScriptSignal", "wait", "Wait"),
];

/// Members that work and have no other name in the reference: the type and the name.
const NO_ENTRY: &[(&str, &str)] = &[
    ("EnumItem", "IsA"),
    ("Humanoid", "SetClickToWalkEnabled"),
    ("Player", "RemoveCharacter"),
];

/// Items that Studio itself lists for these enums, seen only with BetterStudio's own tools so far:
/// the enum and the item.
const ITEMS_WITHOUT_ENTRY: &[(&str, &str)] = &[
    ("AnimationValueNodeType", "FeatureMatching"),
    ("AssetType", "ComputeFunction"),
    ("AssetType", "SpawnEffect"),
    ("AvatarAssetType", "SpawnEffect"),
    ("EasingStyle", "Bezier"),
    ("EasingStyle", "Spring"),
    ("InputActionType", "CFrame"),
    ("KeyCode", "RotationRate"),
    ("KeyCode", "PitchRate"),
    ("KeyCode", "YawRate"),
    ("KeyCode", "RollRate"),
    ("KeyCode", "LinearAcceleration"),
    ("KeyCode", "Gravity"),
    ("KeyCode", "PitchTilt"),
    ("KeyCode", "RollTilt"),
    ("KeyCode", "SpatialOrientation"),
    ("PartType", "Capsule"),
    ("SlimTintMode", "Meshes"),
    ("SlimTintMode", "MeshResourcePtr"),
    ("SlimTintMode", "ContentId"),
    (
        "StudioScriptEditorColorCategories",
        "ReviewableChangeAddedText",
    ),
    (
        "StudioScriptEditorColorCategories",
        "ReviewableChangeRemovedText",
    ),
    ("TeleportMethod", "Teleport"),
    ("TeleportMethod", "TeleportSwitchServer"),
];

/// Today's name of an item that `item` was once called.
pub(super) fn item(of: &str, item: &str) -> Option<&'static str> {
    renamed(OLD_ITEMS, of, item)
}

/// Today's name of a member that `member` was once called, where that isn't only its first letter.
pub(super) fn member(of: &str, member: &str) -> Option<&'static str> {
    renamed(OLD_MEMBERS, of, member)
}

fn renamed(all: &[(&str, &str, &'static str)], of: &str, old: &str) -> Option<&'static str> {
    let mut all = all.iter();
    all.find(|(on, was, _)| (*on, *was) == (of, old))
        .map(|(_, _, today)| *today)
}

/// `BrickColor` for `brickColor`.
pub(super) fn with_a_big_letter(name: &str) -> Option<String> {
    let first = name.chars().next().filter(char::is_ascii_lowercase)?;
    Some(format!("{}{}", first.to_ascii_uppercase(), &name[1..]))
}

/// Whether old names of this class's own members were tried.
pub(super) fn were_tried(class: &str) -> bool {
    // These are for plugins, or are Studio's own.
    !class.starts_with("Plugin") && !class.starts_with("Studio") && !NOT_TRIED.contains(&class)
}

/// Whether this member works although the reference has no entry for it.
pub(super) fn works_without_entry(of: &str, member: &str) -> bool {
    have_without_entry(member).any(|has| has == of)
}

/// The types that have this member although the reference has no entry for it.
pub(super) fn have_without_entry(member: &str) -> impl Iterator<Item = &'static str> {
    let all = NO_ENTRY.iter().filter(move |(_, name)| *name == member);
    all.map(|(of, _)| *of)
}

/// Whether Studio lists this item although the reference has no entry for it.
pub(super) fn is_an_item_without_entry(of: &str, item: &str) -> bool {
    ITEMS_WITHOUT_ENTRY.contains(&(of, item))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use betterstudio_protocol::digest::sha256_hex;

    use super::*;

    /// As many as were seen, and each once. A row that gets lost would bring a false mistake back.
    #[test]
    fn the_lists_have_every_name_that_was_seen() {
        let items: HashSet<_> = OLD_ITEMS.iter().map(|(of, old, _)| (of, old)).collect();
        assert_eq!((items.len(), OLD_ITEMS.len()), (25, 25));
        assert!(OLD_ITEMS.iter().all(|(_, old, today)| old != today));
        let without: HashSet<_> = ITEMS_WITHOUT_ENTRY.iter().collect();
        assert_eq!((without.len(), ITEMS_WITHOUT_ENTRY.len()), (24, 24));
        let not_tried: HashSet<_> = NOT_TRIED.iter().collect();
        assert_eq!((not_tried.len(), NOT_TRIED.len()), (75, 75));
        assert_eq!((OLD_MEMBERS.len(), NO_ENTRY.len()), (5, 3));
    }

    /// These were compared with what Studio showed, row by row. Whoever changes one does that again,
    /// and then puts the new digest here.
    #[test]
    fn the_lists_say_what_was_seen() {
        let all =
            format!("{NOT_TRIED:?}{OLD_ITEMS:?}{OLD_MEMBERS:?}{NO_ENTRY:?}{ITEMS_WITHOUT_ENTRY:?}");
        assert_eq!(
            sha256_hex(all.as_bytes()),
            "68a61c25ca6d718fe83e0baad3823d6736fa667f79c19196251ad561d0e4c7e5"
        );
    }

    #[test]
    fn nothing_for_plugins_or_of_studios_own_was_tried() {
        for (class, expected) in [
            ("Part", true),
            ("PluginGui", false),
            ("StudioService", false),
            ("AnimationTrack", false),
        ] {
            assert_eq!(were_tried(class), expected, "{class}");
        }
    }
}
