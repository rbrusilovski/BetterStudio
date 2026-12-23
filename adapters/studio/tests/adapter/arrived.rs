//! What a person imported by hand, told apart (roadmap 2E, check 10). Every arrival here is built
//! locally in the stand-in for Studio: nothing is uploaded.

use std::path::Path;
use std::time::Duration;

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::import::arrived::{Arrival, ArrivedResult, Before, cant_import};
use betterstudio_model_file::{ModelFile, read_bytes, read_file};
use betterstudio_protocol::{ErrorCode, OperationError};

use crate::by_hand::{Piece, import, pieces};
use crate::glb;
use crate::mock_studio::MockStudio;
use crate::support::{LogDir, STUDIO, world_config};

const MARK: &str = "mark-1";

fn fixture(name: &str) -> ModelFile {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/glb");
    read_file(&folder.join(format!("{name}.glb"))).unwrap()
}

struct Setup {
    studio: MockStudio,
    adapter: StudioAdapter,
    _log: LogDir,
}

impl Setup {
    fn new() -> Self {
        let studio = MockStudio::open();
        let log = LogDir::new();
        let config = world_config(&studio.scenario(), &log, Duration::from_secs(10));
        Self {
            adapter: StudioAdapter::new(config),
            studio,
            _log: log,
        }
    }

    async fn before(&self) -> Before {
        self.adapter.before_import(STUDIO, MARK).await.unwrap()
    }

    async fn look(&self, before: &Before, file: &ModelFile) -> Result<Arrival, OperationError> {
        let look = self.adapter.arrived(STUDIO, MARK, &before.ids, file);
        look.await
    }

    fn import(&self, name: &str, pieces: &[Piece]) {
        self.studio.person::<()>(&import(name, pieces));
    }
}

/// What a look says after `pieces` arrived in an empty place.
async fn after(file: &ModelFile, pieces: &[Piece]) -> Arrival {
    let s = Setup::new();
    let before = s.before().await;
    s.import("Prop", pieces);
    s.look(&before, file).await.unwrap()
}

fn whats(arrival: &Arrival) -> Vec<&str> {
    let all = arrival.differences.iter();
    all.map(|difference| difference.what.as_str()).collect()
}

#[tokio::test]
async fn every_fixture_that_is_a_prop_arrives() {
    for name in [
        "nested_parents",
        "lopsided_axes",
        "multi_material_prop",
        "awkward_prop",
    ] {
        let file = fixture(name);
        assert_eq!(cant_import(&file), None, "{name}");
        let all = pieces(&file, 100);
        let found = after(&file, &all).await;
        assert_eq!(found.result, ArrivedResult::Arrived, "{name}: {found:#?}");
        assert_eq!(found.path.as_deref(), Some("Workspace.Prop"));
        assert_eq!(found.parts.len(), all.len());
        assert!(found.parts_in_file == all.len() && found.parts_matched == all.len());
        for (part, made) in found.parts.iter().zip(&all) {
            assert_eq!(part.object.as_ref(), Some(&made.object), "{name}");
            assert_eq!(part.mesh_id, made.mesh_id.unwrap().to_string());
            assert_eq!(part.triangles, made.triangles);
            let maps = made.maps.iter().flatten().count();
            assert_eq!(part.picture_ids.len(), maps);
        }
        assert!(found.also_there.is_empty() && !found.twice);
    }
}

#[tokio::test]
async fn nothing_arrived_whatever_else_is_or_comes_there() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    // One just like it, imported long ago, and the person moves it later.
    let old = pieces(&file, 500);
    s.import("Prop", &old);
    let before = s.before().await;
    assert_eq!(before.place, "fixture-run-1.rbxl");
    let ids = old.iter().map(|piece| piece.mesh_id.unwrap().to_string());
    assert_eq!(before.ids, ids.collect::<Vec<_>>());
    let nothing = async || {
        let found = s.look(&before, &file).await.unwrap();
        assert_eq!(found.result, ArrivedResult::NothingArrived, "{found:#?}");
        assert!(found.path.is_none() && found.parts.is_empty());
    };
    nothing().await;
    s.studio.person::<()>(
        "workspace.Prop.Name = 'Moved' workspace.Moved.Parent = game:GetService('ServerStorage')",
    );
    nothing().await;
    // A copy of the old one, and one that is only here, have no new asset ID.
    s.import("Copy", &old);
    let mut local = pieces(&file, 900);
    for piece in &mut local {
        piece.mesh_id = None;
    }
    s.import("Local", &local);
    nothing().await;
}

#[tokio::test]
async fn a_part_that_is_missing_or_has_no_picture_makes_it_partly() {
    let file = fixture("multi_material_prop");
    let all = pieces(&file, 100);
    assert!(all.len() > 1);
    let found = after(&file, &all[1..]).await;
    assert_eq!(found.result, ArrivedResult::PartlyArrived, "{found:#?}");
    assert_eq!(whats(&found), ["missing"]);
    assert_eq!(found.parts_matched, all.len() - 1);

    // Its mesh never got to Roblox.
    let mut failed = all.clone();
    failed[0].mesh_id = None;
    let found = after(&file, &failed).await;
    assert_eq!(found.result, ArrivedResult::PartlyArrived, "{found:#?}");
    assert_eq!(whats(&found), ["missing", "no_asset_id"]);
    assert_eq!(found.differences[1].name, failed[0].name);

    let file = fixture("awkward_prop");
    let all = pieces(&file, 100);
    let with_maps = |p: &Piece| p.maps.iter().all(Option::is_some);
    let at = all
        .iter()
        .position(with_maps)
        .expect("a part with every map");
    for map in [0, 1] {
        let mut bare = all.clone();
        bare[at].maps[map] = None;
        let found = after(&file, &bare).await;
        assert_eq!(found.result, ArrivedResult::PartlyArrived, "{found:#?}");
        assert_eq!(whats(&found), ["picture_missing"]);
        assert_eq!(found.parts_matched, all.len());
    }
    // The file has roughness and metalness in one picture. One of them is enough, none isn't.
    let mut bare = all.clone();
    bare[at].maps[3] = None;
    assert_eq!(after(&file, &bare).await.result, ArrivedResult::Arrived);
    bare[at].maps[2] = None;
    let found = after(&file, &bare).await;
    assert_eq!(found.result, ArrivedResult::PartlyArrived);
}

#[tokio::test]
async fn another_file_or_a_changed_one_isnt_this_file() {
    let file = fixture("multi_material_prop");
    let all = pieces(&file, 100);
    let assert_other = |found: &Arrival, what: &str| {
        assert_eq!(
            found.result,
            ArrivedResult::NotThisFile,
            "{what}: {found:#?}"
        );
        assert!(!found.differences.is_empty(), "{what}");
    };
    let other = pieces(&fixture("lopsided_axes"), 100);
    assert_other(&after(&file, &other).await, "another file");

    let mut wrong = all.clone();
    wrong[0].size[1] *= 1.01;
    assert_other(&after(&file, &wrong).await, "one part 1% too high");

    let mut wrong = all.clone();
    *wrong[0].triangles.as_mut().unwrap() += 1;
    assert_other(&after(&file, &wrong).await, "one triangle more");

    // Imported in another unit.
    let mut wrong = all.clone();
    for piece in &mut wrong {
        piece.size = piece.size.map(|side| side * 3.57);
    }
    let found = after(&file, &wrong).await;
    assert_other(&found, "another unit");
    assert_eq!(found.parts_matched, 0);

    // All of it, and a part of a newer version.
    let mut more = all.clone();
    more.push(Piece {
        mesh_id: Some(700),
        size: [9.0; 3],
        ..all[0].clone()
    });
    let found = after(&file, &more).await;
    assert_other(&found, "one part more");
    assert_eq!(found.parts_matched, all.len());
    assert_eq!(whats(&found), ["unexpected"]);
}

#[tokio::test]
async fn names_that_changed_and_axes_that_turned_are_listed_and_no_fault() {
    let file = fixture("multi_material_prop");
    let mut turned = pieces(&file, 100);
    for piece in &mut turned {
        piece.size.rotate_left(1);
        piece.name = "Renamed".into();
        piece.object = "Something".into();
    }
    let found = after(&file, &turned).await;
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
    let notes = found.arranged_differently.join("\n");
    assert!(notes.contains("is the part \"Workspace.Prop.Something_Node.Renamed\""));
    assert!(notes.contains("lie another way"), "{notes}");
}

#[tokio::test]
async fn without_a_count_the_name_has_to_say_it() {
    let file = fixture("multi_material_prop");
    let mut all = pieces(&file, 100);
    for piece in &mut all {
        piece.triangles = None;
    }
    let found = after(&file, &all).await;
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
    let notes = found.arranged_differently.join("\n");
    assert!(notes.contains("matched by name and size"), "{notes}");

    // Under other names it could be this file or another.
    for piece in &mut all {
        piece.name = "Other".into();
        piece.object = "Thing".into();
    }
    let found = after(&file, &all).await;
    assert_eq!(found.result, ArrivedResult::CantTell, "{found:#?}");
    // With another size it can't.
    all[0].size[0] += 1.0;
    let found = after(&file, &all).await;
    assert_eq!(found.result, ArrivedResult::NotThisFile, "{found:#?}");
}

/// Names that start with each other, or repeat, or have no letter: each part still finds its own.
#[tokio::test]
async fn names_that_are_alike_dont_take_each_others_parts() {
    let (points, triangles) = glb::sheet(2);
    let names = ["Box", "Box2", "Box", "箱 1", "...", "Box22"];
    let objects = names.map(|name| (name.to_string(), [0.0; 3]));
    let file = read_bytes(&glb::glb(&objects, &points, &triangles)).unwrap();
    let mut all = pieces(&file, 100);
    for piece in &mut all {
        piece.triangles = None;
        piece.name = "Much too fine".into();
    }
    all.reverse();
    let found = after(&file, &all).await;
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
    let of = |part: usize| found.parts[part].object.as_deref();
    assert_eq!([of(0), of(4)], [Some("Box22"), Some("Box2")]);
}

#[tokio::test]
async fn a_second_import_and_other_new_models_are_named() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    s.import("Other", &pieces(&fixture("lopsided_axes"), 300));
    s.import("Prop", &pieces(&file, 100));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
    assert_eq!(found.path.as_deref(), Some("Workspace.Prop"));
    assert!(found.also_there[0].starts_with("Workspace.Other ("));
    assert!(!found.twice);
    s.import("Prop", &pieces(&file, 200));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
    assert!(found.twice, "{found:#?}");

    // Moved, renamed, and out of its model: still found.
    let code = "for _, c in workspace:GetChildren() do if c:IsA('Model') and c.Name == 'Prop' then \
                c.Name = 'Mine' c.Parent = game:GetService('ReplicatedStorage') break end end";
    s.studio.person::<()>(code);
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
}

#[tokio::test]
async fn a_large_model_is_read_in_pages_and_again_if_it_changes() {
    let (points, triangles) = glb::sheet(1);
    let objects: Vec<_> = (0..250)
        .map(|n| (format!("Tile {n}"), [n as f32, 0.0, 0.0]))
        .collect();
    let file = read_bytes(&glb::glb(&objects, &points, &triangles)).unwrap();
    let s = Setup::new();
    let before = s.before().await;
    s.import("Prop", &pieces(&file, 1000));
    // The first call is `before`. The model changes between the first and the second page.
    s.studio
        .before("import_arrived", 3, "workspace.Prop.Name = 'Late'");
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
    assert_eq!(found.path.as_deref(), Some("Workspace.Late"));
    assert_eq!(found.parts.len(), 250);
    assert_eq!(s.studio.count("import_arrived"), 1 + 2 + 3);
    // Names from the file are data, and a long list is cut.
    assert_eq!(found.arranged_differently.len(), 21);
}

#[tokio::test]
async fn another_place_or_a_playtest_never_says_what_arrived() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    s.import("Prop", &pieces(&file, 100));
    let reason = |error: OperationError| {
        let details = error.details.unwrap();
        (error.code, details["reason"].as_str().unwrap().to_string())
    };
    s.studio.person::<()>("Studio.edit = false");
    let error = s.look(&before, &file).await.unwrap_err();
    assert_eq!(
        reason(error),
        (ErrorCode::CapabilityUnavailable, "not_edit".into())
    );
    s.studio.person::<()>("Studio.edit = true reopen()");
    let error = s.look(&before, &file).await.unwrap_err();
    assert_eq!(
        reason(error),
        (ErrorCode::InvalidRequest, "place_closed".into())
    );
    s.studio
        .person::<()>("force(workspace.BetterStudioFixture, 'Value', 'mine')");
    let error = s.adapter.before_import(STUDIO, MARK).await.unwrap_err();
    assert_eq!(
        reason(error),
        (ErrorCode::PermissionDenied, "not_a_fixture".into())
    );
}

#[tokio::test]
async fn looking_changes_nothing_in_the_place() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    s.import("Prop", &pieces(&file, 100));
    let undo = || s.studio.person::<usize>("return #Studio.undo");
    let was = undo();
    s.look(&before, &file).await.unwrap();
    assert_eq!(undo(), was);
}

#[test]
fn a_rig_or_a_file_with_no_mesh_cant_be_imported_this_way() {
    let why = cant_import(&fixture("rigged_prop")).unwrap();
    assert!(why.contains("bones"), "{why}");
    let mut bytes = glb::glb(&[("A".into(), [0.0; 3])], &glb::TRIANGLE, &[[0, 1, 2]]);
    let mesh = b"\"mesh\":0";
    let at = bytes.windows(mesh.len()).position(|part| part == mesh);
    bytes[at.unwrap() + 1] = b'x';
    assert!(
        cant_import(&read_bytes(&bytes).unwrap())
            .unwrap()
            .contains("no mesh")
    );
}
