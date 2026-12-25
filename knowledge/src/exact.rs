//! What a copy says about exact names, for comparing it with another copy ([`crate::worse`]): it is
//! asked a fixed set of lookups, and to check a few right scripts.
//!
//! The rule that reads this is in [`crate::worse`]. Questions and counts can't see that a name is
//! still there and no longer found on a class that inherits it, or that nothing says any more who may
//! use it.
//!
//! The names and the scripts were chosen before any update was judged by them: well-known ones, over
//! as many kinds and branches of classes as there are. A copy is never compared with an expected
//! answer, only with another copy.

use std::collections::BTreeMap;

use crate::check::ScriptKind;
use crate::error::Result;
use crate::lookup::{Reference, Stated, Status};

/// Asked with `.` throughout: the lookup finds a method that way too.
const NAMES: [&str; 164] = [
    // Members that a class inherits, on classes in different branches.
    "Part.Position",
    "Part.Anchored",
    "Part.Name",
    "Part.Destroy",
    "MeshPart.CanCollide",
    "WedgePart.CFrame",
    "SpawnLocation.Touched",
    "Seat.Transparency",
    "Model.FindFirstChild",
    "Model.GetPivot",
    "Workspace.GetChildren",
    "Workspace.PivotTo",
    "Camera.Parent",
    "Terrain.Size",
    "Tool.GetAttribute",
    "Humanoid.ClassName",
    "Player.ChildAdded",
    "Players.WaitForChild",
    "ReplicatedStorage.IsA",
    "ServerStorage.DescendantAdded",
    "TextLabel.BackgroundColor3",
    "TextButton.Activated",
    "ImageLabel.Visible",
    "ScrollingFrame.AbsoluteSize",
    "ScreenGui.ZIndexBehavior",
    "BillboardGui.Enabled",
    "UIListLayout.SortOrder",
    "PointLight.Brightness",
    "SpotLight.Color",
    "Sound.GetPropertyChangedSignal",
    "ParticleEmitter.SetAttribute",
    "WeldConstraint.IsDescendantOf",
    "HingeConstraint.Attachment0",
    "AlignPosition.Attachment1",
    "BoolValue.Changed",
    "RemoteEvent.Clone",
    "LocalScript.Disabled",
    "ModuleScript.GetFullName",
    "UnionOperation.Material",
    "Highlight.AncestryChanged",
    "OrderedDataStore.GetAsync",
    // Members of their own class: properties, methods, events and callbacks.
    "BasePart.AssemblyLinearVelocity",
    "BasePart.ApplyImpulse",
    "Model.PrimaryPart",
    "Workspace.Gravity",
    "Workspace.Raycast",
    "Humanoid.WalkSpeed",
    "Humanoid.MoveTo",
    "Humanoid.Died",
    "Player.UserId",
    "Player.CharacterAdded",
    "Players.PlayerAdded",
    "Players.GetPlayerFromCharacter",
    "RemoteEvent.FireServer",
    "RemoteEvent.OnServerEvent",
    "RemoteFunction.OnServerInvoke",
    "RemoteFunction.InvokeServer",
    "BindableFunction.OnInvoke",
    "TweenService.Create",
    "RunService.Heartbeat",
    "UserInputService.InputBegan",
    "ContextActionService.BindAction",
    "DataStoreService.GetDataStore",
    "GlobalDataStore.SetAsync",
    "GlobalDataStore.UpdateAsync",
    "MarketplaceService.ProcessReceipt",
    "MarketplaceService.PromptProductPurchase",
    "TeleportService.TeleportAsync",
    "HttpService.JSONDecode",
    "HttpService.RequestAsync",
    "CollectionService.GetTagged",
    "PathfindingService.CreatePath",
    "Path.ComputeAsync",
    "Animator.LoadAnimation",
    "AnimationTrack.Play",
    "Sound.TimePosition",
    "Lighting.ClockTime",
    "Camera.ViewportSize",
    "GuiObject.AnchorPoint",
    "TextBox.FocusLost",
    "ProximityPrompt.Triggered",
    "ClickDetector.MouseClick",
    "ScreenGui.ResetOnSpawn",
    "MessagingService.PublishAsync",
    "Debris.AddItem",
    "ServiceProvider.GetService",
    // Classes, by what they inherit and their tags.
    "Part",
    "Humanoid",
    "TextButton",
    "Workspace",
    "Players",
    "ServerScriptService",
    "BasePart",
    "GuiObject",
    // What not every script may use.
    "Plugin.CreateToolbar",
    "Plugin.Activate",
    "PluginToolbar.CreateButton",
    "Selection.Get",
    "ChangeHistoryService.OnUndo",
    "ChangeHistoryService.TryBeginRecording",
    "ScriptEditorService.GetEditorSource",
    "StudioService.GetUserId",
    "RunService.Run",
    "HttpService.HttpEnabled",
    "Lighting.Technology",
    "MaterialVariant.BaseMaterial",
    "SurfaceAppearance.ColorMap",
    "StarterPlayer.AllowCustomAnimations",
    "MeshPart.HasSkinnedMesh",
    "Part.RobloxLocked",
    // Deprecated ones: an answer has to keep saying so.
    "BodyVelocity",
    "BodyPosition",
    "RocketPropulsion",
    "Humanoid.LoadAnimation",
    "Sound.Pitch",
    "BasePart.Velocity",
    "Model.SetPrimaryPartCFrame",
    "Player.GetRankInGroup",
    "GuiObject.TweenPosition",
    "Folder.Remove",
    // Datatypes, libraries and globals.
    "Vector3.new",
    "Vector3.Magnitude",
    "Vector3.Lerp",
    "Vector3.zero",
    "CFrame.LookVector",
    "CFrame.lookAt",
    "CFrame.ToWorldSpace",
    "Color3.fromRGB",
    "UDim2.fromScale",
    "UDim2.X",
    "TweenInfo.new",
    "TweenInfo.Time",
    "RaycastParams.FilterType",
    "RaycastResult.Instance",
    "Instance.new",
    "RBXScriptSignal.Connect",
    "RBXScriptConnection.Disconnect",
    "NumberRange.Min",
    "Random.NextInteger",
    "DateTime.now",
    "OverlapParams.MaxParts",
    "task.spawn",
    "task.wait",
    "string.format",
    "string.split",
    "table.insert",
    "table.find",
    "math.clamp",
    "math.pi",
    "os.time",
    "coroutine.wrap",
    "buffer.create",
    "utf8.char",
    "debug.traceback",
    "bit32.band",
    // Enums and their items.
    "Enum.Material",
    "Enum.Material.Plastic",
    "Enum.KeyCode.E",
    "Enum.EasingStyle.Quad",
    "Enum.EasingDirection.Out",
    "Enum.HumanoidStateType.Jumping",
    "Enum.UserInputType.MouseButton1",
    "Enum.RaycastFilterType.Exclude",
    "Enum.PartType.Ball",
];

/// Scripts of our own without a mistake or anything outdated. No use in them is hidden behind a type
/// that the text doesn't say.
const SCRIPTS: [(ScriptKind, &str); 3] = [
    (ScriptKind::Server, include_str!("exact/server.luau")),
    (ScriptKind::Client, include_str!("exact/client.luau")),
    (ScriptKind::Plugin, include_str!("exact/plugin.luau")),
];

/// One name as one copy has it.
struct Looked {
    status: Status,
    /// What `betterstudio knowledge changes` calls the entries it is.
    labels: Vec<String>,
    stated: Vec<Stated>,
}

/// One script as one copy judges it.
struct Judged {
    /// The uses that it calls mistakes or outdated: where each is, and what the script has there.
    wrong: BTreeMap<usize, String>,
    /// How many uses there are, also those that it can't judge.
    uses: usize,
}

/// What one copy says.
pub(crate) struct Exact {
    names: Vec<Looked>,
    scripts: Vec<Judged>,
    /// Without the engine data nobody can tell what a class inherits, or a name's type.
    has_engine_data: bool,
}

impl Exact {
    pub fn of(reference: &Reference) -> Result<Self> {
        let look = |name: &&str| {
            let (status, labels, stated) = reference.stated(name)?;
            Ok(Looked {
                status,
                labels,
                stated,
            })
        };
        let judge = |(kind, script): &(ScriptKind, &str)| {
            let (wrong, uses) = reference.wrong_uses(script, *kind)?;
            Ok(Judged { wrong, uses })
        };
        Ok(Self {
            names: NAMES.iter().map(look).collect::<Result<_>>()?,
            scripts: SCRIPTS.iter().map(judge).collect::<Result<_>>()?,
            has_engine_data: reference.snapshot().manifest().engine_data,
        })
    }

    /// How many names and uses it was asked about.
    pub fn asked(&self) -> usize {
        let uses: usize = self.scripts.iter().map(|of| of.uses).sum();
        self.names.len() + uses
    }

    /// How many names are found and uses aren't called wrong.
    pub fn right(&self) -> usize {
        let found = self.names.iter().filter(|name| name.is_found()).count();
        let right = self
            .scripts
            .iter()
            .map(|of| of.uses.saturating_sub(of.wrong.len()));
        found + right.sum::<usize>()
    }

    /// What `new` says worse than this copy, each with how. Not what `is_right` says is right to be
    /// lost, by a name as it is here or as `betterstudio knowledge changes` writes it.
    pub fn worse_in(&self, new: &Self, is_right: impl Fn(&str) -> bool) -> Vec<String> {
        let same_kind = self.has_engine_data == new.has_engine_data;
        let mut worse = Vec::new();
        for (name, (old, new)) in NAMES.iter().zip(self.names.iter().zip(&new.names)) {
            let allowed = old.labels.iter().any(|label| is_right(label)) || is_right(name);
            if let Some(how) = old.worse_in(new, same_kind)
                && !allowed
            {
                worse.push(format!("{name}: {how}"));
            }
        }
        let both = self.scripts.iter().zip(&new.scripts);
        for ((kind, script), (old, new)) in SCRIPTS.iter().zip(both) {
            for (at, written) in &new.wrong {
                if !old.wrong.contains_key(at) && !is_right(written) {
                    let line = script[..*at].matches('\n').count() + 1;
                    let kind = kind.as_str();
                    worse.push(format!(
                        "{written}: a right use is called wrong or outdated ({kind} script, line \
                         {line})"
                    ));
                }
            }
        }
        worse
    }
}

impl Looked {
    fn is_found(&self) -> bool {
        self.status == Status::Found
    }

    /// `same_kind`: whether both copies have the engine data, or neither.
    fn worse_in(&self, new: &Self, same_kind: bool) -> Option<String> {
        if !self.is_found() {
            return None;
        }
        if !new.is_found() {
            // Removing the engine data does this, not the update.
            let expected = !same_kind && new.status == Status::CantTell;
            return (!expected).then(|| "not found there any more".into());
        }
        if !same_kind {
            return None;
        }
        let mut gone: Vec<&str> = Vec::new();
        for (old, new) in self.stated.iter().zip(&new.stated) {
            gone.extend(old.gone_in(new));
        }
        gone.dedup();
        (!gone.is_empty()).then(|| format!("no longer says its {}", gone.join(", ")))
    }
}
