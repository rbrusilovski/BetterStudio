//! What a person imported by hand, told apart (roadmap 2E, check 10). Every arrival here is built
//! locally in the stand-in for Studio: nothing is uploaded.

use std::path::Path;
use std::time::Duration;

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::import::arrived::{
    Arrival, ArrivedResult, Before, Doubt, Sought, cant_import,
};
use betterstudio_model_file::{ModelFile, read_bytes, read_file};
use betterstudio_protocol::{ErrorCode, OperationError};

use crate::by_hand::{Piece, import, pieces};
use crate::glb;
use crate::mock_studio::MockStudio;
use crate::support::{LogDir, STUDIO, world_config};

const MARK: &str = "mark-1";
/// What the copy to import is named, and so the model.
const NAME: &str = "Prop-bs0123abcd";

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
        self.look_again(before, file, &[], false).await
    }

    /// A look after the import was seen with these mesh IDs, `whole` or not.
    async fn look_again(
        &self,
        before: &Before,
        file: &ModelFile,
        seen: &[String],
        whole: bool,
    ) -> Result<Arrival, OperationError> {
        let sought = Sought {
            mark: MARK,
            known: &before.ids,
            name: NAME,
            seen,
            seen_whole: whole,
            file,
        };
        self.adapter.arrived(STUDIO, sought).await
    }

    fn import(&self, name: &str, pieces: &[Piece]) {
        self.studio.person::<()>(&import(name, pieces));
    }
}

/// What a look says after `pieces` arrived in an empty place.
async fn after(file: &ModelFile, pieces: &[Piece]) -> Arrival {
    let s = Setup::new();
    let before = s.before().await;
    s.import(NAME, pieces);
    let found = s.look(&before, file).await.unwrap();
    assert!(found.is_ours);
    found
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
        assert_eq!(found.path.as_deref(), Some("Workspace.Prop-bs0123abcd"));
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
    assert!(notes.contains("is the part \"Workspace.Prop-bs0123abcd.Something_Node.Renamed\""));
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
    let other_names = ArrivedResult::CantTell(Doubt::OtherNames);
    assert_eq!(found.result, other_names, "{found:#?}");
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
    s.import(NAME, &pieces(&file, 100));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
    assert_eq!(found.path.as_deref(), Some("Workspace.Prop-bs0123abcd"));
    assert!(found.also_there[0].starts_with("Workspace.Other ("));
    // A copy that was made in Studio is no second upload.
    s.import(NAME, &pieces(&file, 100));
    assert!(!s.look(&before, &file).await.unwrap().twice);
    s.import(NAME, &pieces(&file, 200));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
    assert!(found.twice, "{found:#?}");

    // The first came only partly, and the person did it again.
    let s = Setup::new();
    let before = s.before().await;
    s.import(NAME, &pieces(&file, 100)[1..]);
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::PartlyArrived);
    assert!(!found.twice);
    s.import(NAME, &pieces(&file, 200));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
    assert!(found.twice, "{found:#?}");
}

/// Once it was seen, a person may do with it what they like: its meshes tell what it is.
#[tokio::test]
async fn it_is_found_wherever_it_is_and_whatever_its_name() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    s.import(NAME, &pieces(&file, 100));
    s.studio.person::<()>(&format!(
        "local shelf = Instance.new('Folder') shelf.Name = 'StarterPack' shelf.Parent = game \
         workspace['{NAME}'].Parent = shelf"
    ));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
    let seen: Vec<String> = found.parts.iter().map(|p| p.mesh_id.clone()).collect();

    // In a group with another new model, a local one, and copies of some of its parts, before and after
    // it gets a name of the person's own.
    s.import("Set", &pieces(&fixture("lopsided_axes"), 300));
    let mut local = pieces(&file, 900);
    for piece in &mut local {
        piece.mesh_id = None;
    }
    s.import("Local", &local);
    s.import("Copy", &pieces(&file, 100)[1..]);
    s.studio.person::<()>(&format!(
        "game.StarterPack['{NAME}'].Parent = workspace.Set \
         workspace.Local.Parent = workspace.Set workspace.Copy.Parent = workspace.Set"
    ));
    for rename in ["", "Mine"] {
        if !rename.is_empty() {
            s.studio
                .person::<()>(&format!("workspace.Set['{NAME}'].Name = '{rename}'"));
        }
        let found = s.look_again(&before, &file, &seen, true).await.unwrap();
        assert!(found.is_ours);
        assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
        assert_eq!(found.differences, []);
    }
    // Had it never been seen whole, those meshes could be of something else that was in it.
    let found = s.look_again(&before, &file, &seen, false).await.unwrap();
    let never_whole = ArrivedResult::CantTell(Doubt::NeverWhole);
    assert_eq!(found.result, never_whole, "{found:#?}");
    // Without having been seen, it is in a model with other things, under no name of its own.
    let found = s.look(&before, &file).await.unwrap();
    assert!(!found.is_ours && found.result != ArrivedResult::Arrived);
}

/// Two files can differ only in what the check can't see, such as a color.
#[tokio::test]
async fn one_that_only_looks_like_it_never_arrived() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    // Another prop doesn't fit, and one with the tag of another import isn't this one.
    s.import("Barrel", &pieces(&fixture("lopsided_axes"), 300));
    s.import("Prop-bs99999999", &pieces(&file, 100));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::NothingArrived, "{found:#?}");
    assert!(!found.is_ours && found.path.is_none());
    assert_eq!(found.also_there.len(), 2);
    // With no tag at all, nobody can tell.
    s.import("Prop", &pieces(&file, 200));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::CantTell(Doubt::NoTag));
    assert_eq!(found.path.as_deref(), Some("Workspace.Prop"));
    assert!(found.arranged_differently[0].contains("\"Prop-bs0123abcd\""));
    // Studio may put something behind the name. That is no other import's tag.
    s.studio
        .person::<()>(&format!("workspace.Prop.Name = '{NAME}.glb'"));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::CantTell(Doubt::NoTag));
    // If this import was there and is gone, one that looks like it isn't it.
    let seen = ["777".to_string()];
    let found = s.look_again(&before, &file, &seen, true).await.unwrap();
    assert_eq!(found.result, ArrivedResult::NothingArrived, "{found:#?}");
    assert_eq!(found.also_there.len(), 3);
}

/// A file's own name, and the names of the objects in it, can hold the tag of another import.
#[tokio::test]
async fn the_tag_in_another_file_doesnt_count() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    // This import's copy was put in the project, and imported with a yes and a tag of its own.
    let other = format!("{NAME}-bs62fb72a5");
    s.import(&other, &pieces(&file, 100));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::NothingArrived, "{found:#?}");
    assert!(!found.is_ours && found.path.is_none());
    assert_eq!(found.also_there.len(), 1);

    // Another file, with an object of that name in it.
    for outer in ["Barrel-bs62fb72a5", "Barrel"] {
        let s = Setup::new();
        let before = s.before().await;
        s.import(outer, &pieces(&fixture("lopsided_axes"), 300));
        s.import(NAME, &pieces(&file, 100));
        s.studio.person::<()>(&format!(
            "workspace['{NAME}'].Parent = workspace['{outer}']"
        ));
        let found = s.look(&before, &file).await.unwrap();
        let inside = Doubt::Inside(format!("Workspace.{outer}"));
        assert_eq!(found.result, ArrivedResult::CantTell(inside), "{found:#?}");
        assert!(!found.is_ours);
    }
}

/// What was anywhere in the place before doesn't count, even under the right name.
#[tokio::test]
async fn an_old_model_doesnt_count_wherever_it_was() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    s.import("Old", &pieces(&file, 500));
    s.studio.person::<()>(
        "local shelf = Instance.new('Folder') shelf.Name = 'StarterPack' shelf.Parent = game \
         workspace.Old.Parent = shelf",
    );
    let before = s.before().await;
    assert_eq!(before.ids.len(), 3);
    s.studio
        .person::<()>("game.StarterPack.Old.Parent = workspace");
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::NothingArrived);
    s.studio
        .person::<()>(&format!("workspace.Old.Name = '{NAME}'"));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::CantTell(Doubt::NothingNew));
    assert!(!found.is_ours);
    assert_eq!(whats(&found).last(), Some(&"not_new"));

    // One that was deleted before the steps, and that undo brings back.
    let s = Setup::new();
    s.import("Old", &pieces(&file, 500));
    s.studio.person::<()>("workspace.Old:Destroy()");
    let before = s.before().await;
    assert!(before.ids.is_empty());
    s.studio.person::<()>("undo()");
    let found = s.look(&before, &file).await.unwrap();
    assert_ne!(found.result, ArrivedResult::Arrived, "{found:#?}");
    assert!(!found.is_ours);
}

/// Two imports that look alike, and somebody puts one in the other's model.
#[tokio::test]
async fn a_part_of_another_import_never_completes_this_one() {
    let file = fixture("multi_material_prop");
    let other = "Blue-bs62fb72a5";
    let all = pieces(&file, 100);
    // Of this one everything is there, a part is missing, also when the other one's triangles can't be
    // counted, or all is gone but the model.
    for (left, counted) in [
        (all.clone(), true),
        (all[1..].to_vec(), true),
        (all[1..].to_vec(), false),
        (vec![], true),
    ] {
        let s = Setup::new();
        let before = s.before().await;
        s.import(NAME, &left);
        let mut others = pieces(&file, 200)[..all.len() - left.len().min(2)].to_vec();
        if !counted {
            for piece in &mut others {
                piece.triangles = None;
                piece.name = "Other".into();
            }
        }
        s.import(other, &others);
        s.studio.person::<()>(&format!(
            "workspace['{other}'].Parent = workspace['{NAME}']"
        ));
        let found = s.look(&before, &file).await.unwrap();
        assert_eq!(found.result, ArrivedResult::NotThisFile, "{found:#?}");
        assert_eq!(found.parts_matched, left.len());
    }
    // A file made from an earlier import can have a name like that in it.
    let (points, triangles) = glb::sheet(2);
    let objects = [(other.to_string(), [0.0; 3])];
    let file = read_bytes(&glb::glb(&objects, &points, &triangles)).unwrap();
    let mut named = pieces(&file, 300);
    named[0].name = other.into();
    let found = after(&file, &named).await;
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
}

#[tokio::test]
async fn parts_that_arent_anchored_are_counted() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let before = s.before().await;
    s.import(NAME, &pieces(&file, 100));
    assert_eq!(s.look(&before, &file).await.unwrap().not_anchored, 0);
    s.studio.person::<()>(&format!(
        "for _, part in workspace['{NAME}']:GetDescendants() do \
         if part:IsA('MeshPart') then part.Anchored = false break end end"
    ));
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
    assert_eq!(found.not_anchored, 1);
}

/// Studio writes the address of a mesh in more than one way.
#[tokio::test]
async fn a_mesh_is_known_by_its_asset_id_however_its_address_is_written() {
    let file = fixture("multi_material_prop");
    let s = Setup::new();
    let other_addresses = |name: &str| {
        s.studio
            .person::<()>(&format!("other_addresses(workspace['{name}'])"));
    };
    let old = pieces(&file, 500);
    s.import("Old", &old);
    other_addresses("Old");
    let before = s.before().await;
    let ids = old.iter().map(|piece| piece.mesh_id.unwrap().to_string());
    assert_eq!(before.ids, ids.collect::<Vec<_>>());
    s.import(NAME, &pieces(&file, 100));
    other_addresses(NAME);
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
}

#[tokio::test]
async fn an_upload_that_failed_whole_is_seen() {
    let file = fixture("multi_material_prop");
    let mut all = pieces(&file, 100);
    for piece in &mut all {
        piece.mesh_id = None;
    }
    let s = Setup::new();
    let before = s.before().await;
    s.import(NAME, &all);
    // A local model can have that name too.
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::CantTell(Doubt::NothingNew));
    assert!(!found.is_ours);
    let names = ["missing", "missing", "missing"];
    assert_eq!(whats(&found)[..3], names);
    assert_eq!(whats(&found)[3], "no_asset_id");
}

/// Two parts can be alike but for a picture. Studio may list them in any order.
#[tokio::test]
async fn the_order_of_the_parts_makes_no_difference() {
    let mut file = fixture("multi_material_prop");
    let object = (file.objects.iter()).find_map(|object| object.mesh);
    let mesh = &mut file.meshes[object.unwrap()];
    let has_picture =
        |m: &Option<usize>| m.is_some_and(|m| file.materials[m].color_image.is_some());
    let painted = mesh
        .pieces
        .iter()
        .find(|piece| has_picture(&piece.material));
    let painted = painted.expect("a piece with a picture").clone();
    let mut bare = painted.clone();
    bare.material = None;
    for pieces_in_file in [[painted.clone(), bare.clone()], [bare, painted]] {
        file.meshes[object.unwrap()].pieces = pieces_in_file.to_vec();
        let mut all = pieces(&file, 100);
        for _ in 0..2 {
            let found = after(&file, &all).await;
            assert_eq!(found.result, ArrivedResult::Arrived, "{found:#?}");
            all.reverse();
        }
        // It still notices that the picture isn't there.
        for piece in &mut all {
            piece.maps = [None; 4];
        }
        let found = after(&file, &all).await;
        assert_eq!(whats(&found), ["picture_missing"], "{found:#?}");
    }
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
    s.import(NAME, &pieces(&file, 1000));
    // The first call is `before`. The model changes between the first and the second page.
    s.studio.before(
        "import_arrived",
        3,
        "workspace['Prop-bs0123abcd'].Name = 'Late-bs0123abcd'",
    );
    let found = s.look(&before, &file).await.unwrap();
    assert_eq!(found.result, ArrivedResult::Arrived);
    assert_eq!(found.path.as_deref(), Some("Workspace.Late-bs0123abcd"));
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
