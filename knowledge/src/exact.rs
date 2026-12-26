//! What a copy says about exact names, for comparing it with another copy ([`crate::worse`]): it is
//! asked a fixed set of lookups.
//!
//! The rule that reads this is in [`crate::worse`]. Questions and counts can't see that a name is
//! still there and no longer found on a class that inherits it, or that nothing says any more who may
//! use it.
//!
//! The names were chosen before any update was judged by them: well-known ones, over as many kinds
//! and branches of classes as there are. A copy is never compared with an expected
//! answer, only with another copy.

use crate::error::Result;
use crate::lookup::{Reference, Stated, Status};

/// Asked with `.` throughout: the lookup finds a method that way too.
/// The Studio adapter's test `only_the_templates_are_sent_as_luau` forbids a few names in Rust files,
/// such as the calls that reach the web. Those can't be here.
const NAMES: [&str; 168] = [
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
    // `game`, which nearly every script begins with. Its services come from its superclass, and these
    // are more than the rule lets go, so it can't lose that alone and pass.
    "DataModel",
    "DataModel.FindService",
    "DataModel.Close",
    "DataModel.ServiceAdded",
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
    "HttpService.GenerateGUID",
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
    "Workspace.GetServerTimeNow",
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

/// One name as one copy has it.
struct Looked {
    status: Status,
    /// What `betterstudio knowledge changes` calls the entries it is.
    labels: Vec<String>,
    stated: Vec<Stated>,
}

/// What one copy says.
pub(crate) struct Exact {
    names: Vec<Looked>,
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
        Ok(Self {
            names: NAMES.iter().map(look).collect::<Result<_>>()?,
            has_engine_data: reference.snapshot().manifest().engine_data,
        })
    }

    /// How this copy's lookups compare with those of `new`. A loss doesn't count when `is_right` says
    /// that it is right, by a name as it is here or as `betterstudio knowledge changes` writes it.
    pub fn compare(&self, new: &Self, is_right: impl Fn(&str) -> bool) -> Compared {
        let same_kind = self.has_engine_data == new.has_engine_data;
        let mut compared = Compared::default();
        for (name, (old, new)) in NAMES.iter().zip(self.names.iter().zip(&new.names)) {
            // Not having the engine data does this, not the update. So there is nothing to compare.
            if !same_kind && [old.status, new.status].contains(&Status::CantTell) {
                continue;
            }
            compared.asked += 1;
            if old.status != Status::Found {
                continue;
            }
            compared.found += 1;
            let allowed = old.labels.iter().any(|label| is_right(label)) || is_right(name);
            if let Some(how) = old.worse_in(new, same_kind)
                && !allowed
            {
                compared.worse.push(format!("{name}: {how}"));
            }
        }
        compared
    }
}

/// How the lookups of two copies compare.
#[derive(Default)]
pub(crate) struct Compared {
    /// How many names both copies can tell about.
    pub asked: usize,
    /// How many of those the old copy finds.
    pub found: usize,
    /// Each that the new one says worse, with how.
    pub worse: Vec<String>,
}

impl Looked {
    /// `same_kind`: whether both copies have the engine data, or neither.
    fn worse_in(&self, new: &Self, same_kind: bool) -> Option<String> {
        if new.status != Status::Found {
            return Some("not found there any more".into());
        }
        let mut says: Vec<String> = Vec::new();
        for (old, new) in self.stated.iter().zip(&new.stated) {
            let worse = if same_kind {
                old.worse_in(new)
            } else if old.newly_deprecated_in(new) {
                vec!["is deprecated there".into()]
            } else {
                Vec::new()
            };
            for how in worse {
                if !says.contains(&how) {
                    says.push(how);
                }
            }
        }
        (!says.is_empty()).then(|| says.join(", and "))
    }
}
