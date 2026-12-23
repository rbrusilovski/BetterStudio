//! `asset.import` and `asset.check` in a real Studio (roadmap 2E, checks 3 to 7), as `LIVE.md`,
//! "Building a model file", says. [`builds`] and [`cut_offs`] also run in CI against the stand-in for
//! Studio (`support/mock_studio.rs`), so that a person's sitting isn't spent on mistakes in here.
//!
//! Every model is named `BS import …`, and all of them are deleted at the end but the one that
//! `live_import_reopened` looks at.

#[path = "../support/glb.rs"]
mod glb;
#[path = "../support/mock_studio.rs"]
mod mock_studio;

use std::path::Path;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::import::{
    Collision, ImportOptions, ImportOutcome, ImportPlan, ModelReport, ModelResult, Show, SourceFile,
};
use betterstudio_adapter_studio::test_support::kill_server;
use betterstudio_model_file::{ModelFile, read_bytes};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationError};
use serde_json::{Value, json};

use super::live_common::{Evidence, fake_adapter, ms, say};
use super::{Live, RawClient};

/// The model that is left for `live_import_reopened`, and the file it is built from.
const LEFT: (&str, &str) = ("BS import left", "multi_material_prop");

fn fixture(name: &str) -> (ModelFile, Value) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/glb");
    let file = std::fs::read(folder.join(format!("{name}.glb"))).unwrap();
    let expected = std::fs::read_to_string(folder.join(format!("{name}.expected.json"))).unwrap();
    (
        read_bytes(&file).unwrap(),
        serde_json::from_str(&expected).unwrap(),
    )
}

fn source(file: &ModelFile) -> SourceFile {
    SourceFile {
        path: "live.glb".into(),
        sha256: file.sha256.clone(),
        bytes: file.bytes,
        made_with: file.made_with.clone(),
    }
}

fn plan(file: &ModelFile, name: &str, options: ImportOptions) -> ImportPlan {
    ImportPlan::new(file, name.into(), options, &mut || Ok(())).unwrap()
}

/// One Studio to build in.
struct Bench<'a> {
    adapter: &'a StudioAdapter,
    studio_id: &'a str,
}

impl Bench<'_> {
    async fn import(&self, file: &ModelFile, name: &str, options: ImportOptions) -> ImportOutcome {
        let plan = plan(file, name, options);
        self.adapter
            .import_model(
                &plan,
                self.studio_id,
                source(file),
                false,
                std::future::pending(),
                || Ok(()),
            )
            .await
    }

    /// An import that is cancelled after `wait`.
    async fn cancelled(&self, file: &ModelFile, name: &str, wait: Duration) -> ImportOutcome {
        let plan = plan(file, name, ImportOptions::default());
        let stop = async {
            tokio::time::sleep(wait).await;
            OperationError {
                code: ErrorCode::Cancelled,
                message: "Cancelled by the test.".into(),
                resource: None,
                details: None,
                retriable: false,
            }
        };
        self.adapter
            .import_model(&plan, self.studio_id, source(file), false, stop, || Ok(()))
            .await
    }

    async fn check(&self, file: &ModelFile, name: &str) -> Result<ModelReport, String> {
        let plan = plan(file, name, ImportOptions::default());
        let checked = self
            .adapter
            .check_model(&plan, self.studio_id, source(file));
        let checked = checked.await.map_err(|e| e.message)?;
        Ok(checked.0)
    }
}

fn options(show: Show, collision: Collision) -> ImportOptions {
    ImportOptions { show, collision }
}

/// What to keep of an import as evidence.
fn told(out: &ImportOutcome, started: Instant) -> Value {
    json!({
        "ms": ms(started),
        "state": out.change,
        "result": out.report.result,
        "summary": out.report.summary,
        "needs": out.report.needs,
        "differences": out.report.differences,
        "errors": out.errors,
        "warnings": out.warnings.iter().map(|w| &w.message).collect::<Vec<_>>(),
    })
}

/// How what Studio has differs from what the Blender scene has: names, parents, triangles, and
/// positions within 0.001 studs. The adapter compared it with its own reading of the file; this
/// compares it with the numbers worked out from the scene, never from the file.
fn against_blender(report: &ModelReport, expected: &Value) -> Vec<String> {
    let mut wrong = Vec::new();
    for (name, wanted) in expected["objects"].as_object().unwrap() {
        let Some(found) = report.objects.iter().find(|o| o.name == *name) else {
            wrong.push(format!("{name:?} isn't there"));
            continue;
        };
        let parent = found.parent.map(|p| report.objects[p].name.as_str());
        let wanted_parent = wanted["parent"].as_str().unwrap_or(&report.name);
        if parent != Some(wanted_parent) {
            wrong.push(format!(
                "{name:?} is in {parent:?}, not in {wanted_parent:?}"
            ));
        }
        let position = found.position.unwrap_or([f64::NAN; 3]);
        let off = (0..3).any(|i| {
            let wanted = wanted["position"][i].as_f64().unwrap();
            // The numbers in the file are rounded to six places. A position that isn't a number is off.
            let far = (position[i] - wanted).abs();
            far.is_nan() || far > 0.001 + 2e-6
        });
        if off {
            wrong.push(format!(
                "{name:?} is at {position:?}, not at {}",
                wanted["position"]
            ));
        }
        if let Some(mesh) = wanted["mesh"].as_str() {
            let pieces = expected["meshes"][mesh]["pieces"].as_array().unwrap();
            let wanted: u64 = pieces
                .iter()
                .map(|p| p["triangles"].as_u64().unwrap())
                .sum();
            let parts = report.objects.iter().filter(|o| {
                o.index == found.index || (o.parent == Some(found.index) && pieces.len() > 1)
            });
            let has: usize = parts.filter_map(|o| o.triangles).sum();
            if has as u64 != wanted {
                wrong.push(format!("{name:?} has {has} triangles, not {wanted}"));
            }
        }
    }
    wrong
}

/// The one build that Studio didn't make as asked: `Crate_Label` of this file is exactly flat, and
/// Studio 0.751 on macOS gave it no hull (seen once, 2026-12-23).
fn has_no_hull(file: &str, how: ImportOptions) -> bool {
    file == "multi_material_prop" && how.collision == Collision::Hull
}

/// Whether the answer says just that: a ray goes through the label, and everything else was compared
/// and is right. `false` also if the label is solid after all.
fn only_the_label_has_no_hull(out: &ImportOutcome) -> bool {
    let [difference] = &out.report.differences.first[..] else {
        return false;
    };
    let the_label = difference.object == "Crate_Label"
        && difference.what == "solid"
        && difference.found == "a ray went through it";
    let the_rest = out
        .checks
        .iter()
        .all(|check| check.matched + usize::from(check.name == "collision") == check.expected);
    out.report.result == ModelResult::Differs
        && out.change == Some(ChangeState::Synced)
        && out.report.differences.total == 1
        && the_label
        && the_rest
}

/// What to say when the answer says anything else.
fn other_than_no_hull(out: &ImportOutcome) -> String {
    let expected = "expected exactly one difference, `solid` on Crate_Label, because Studio gave this flat part no hull before.";
    let summary = &out.report.summary;
    if out.change == Some(ChangeState::Verified) {
        return format!(
            "{expected} It didn't come: the label is solid here. So what the `hull` option warns of doesn't happen in this Studio: send this back as a finding. {summary}"
        );
    }
    let found: Vec<String> = (out.report.differences.first.iter())
        .map(|d| {
            format!(
                "`{}` on {}: expected {}, found {}",
                d.what, d.object, d.expected, d.found
            )
        })
        .collect();
    format!(
        "{expected} This is something else. Found: [{}]. {summary}",
        found.join("; ")
    )
}

/// Builds every fixture file in every way, a mesh at the limit, and many parts (checks 3 to 6).
/// Gives what went wrong, and the names of the models it made.
async fn builds(bench: &Bench<'_>, evidence: &mut Evidence) -> (Vec<String>, Vec<String>) {
    let mut wrong = Vec::new();
    let mut made = Vec::new();
    let mut rows = serde_json::Map::new();
    let plain = ImportOptions::default();
    let mut cases = vec![(LEFT.0.to_string(), LEFT.1, plain)];
    for name in [
        "nested_parents",
        "lopsided_axes",
        "awkward_prop",
        "rigged_prop",
    ] {
        cases.push((format!("BS import {name}"), name, plain));
    }
    for name in ["multi_material_prop", "awkward_prop", "rigged_prop"] {
        let all = options(Show::AllMaps, Collision::Default);
        cases.push((format!("BS import {name} maps"), name, all));
    }
    for collision in [Collision::Box, Collision::Hull, Collision::Precise] {
        for name in ["lopsided_axes", "multi_material_prop"] {
            let how = options(Show::Color, collision);
            cases.push((format!("BS import {name} {collision:?}"), name, how));
        }
    }
    for (model, name, how) in cases {
        let (file, expected) = fixture(name);
        let started = Instant::now();
        let out = bench.import(&file, &model, how).await;
        let mut row = told(&out, started);
        let off = against_blender(&out.report, &expected);
        row["against_blender"] = json!(off);
        let right = if has_no_hull(name, how) {
            only_the_label_has_no_hull(&out)
        } else {
            out.change == Some(ChangeState::Verified)
        };
        if !right && has_no_hull(name, how) {
            wrong.push(format!("{model}: {}", other_than_no_hull(&out)));
        } else if !right {
            wrong.push(format!("{model}: {}", out.report.summary));
        } else if !off.is_empty() {
            wrong.push(format!("{model}: {}", off.join("; ")));
        }
        if out.change.is_some() {
            made.push(model.clone());
        }
        rows.insert(model, row);
    }

    let one = [("Sheet".to_string(), [0.0, 0.0, 40.0])];
    let (points, triangles) = glb::sheet(100);
    let large = read_bytes(&glb::glb(&one, &points, &triangles)).unwrap();
    let parts: Vec<(String, [f32; 3])> = (0..300)
        .map(|i| {
            (
                format!("Tile {i}"),
                [(i % 20) as f32 * 3.0, 0.0, 60.0 + (i / 20) as f32 * 3.0],
            )
        })
        .collect();
    let (points, triangles) = glb::sheet(4);
    let many = read_bytes(&glb::glb(&parts, &points, &triangles)).unwrap();
    for (model, file, how, must) in [
        ("BS import 20000 triangles", &large, plain, true),
        // About 14 s on a fast Mac, and one call may take 30 s, so a slower PC may refuse it.
        (
            "BS import 20000 triangles Precise",
            &large,
            options(Show::Color, Collision::Precise),
            false,
        ),
        ("BS import 300 parts", &many, plain, true),
    ] {
        let started = Instant::now();
        let out = bench.import(file, model, how).await;
        rows.insert(model.into(), told(&out, started));
        let honest = !must && out.change.is_none() && !out.errors.is_empty();
        if out.change != Some(ChangeState::Verified) && !honest {
            wrong.push(format!("{model}: {}", out.report.summary));
        }
        if out.change.is_some() {
            made.push(model.into());
        }
    }

    // The same name again: refused, and still one.
    let (file, _) = fixture(LEFT.1);
    let started = Instant::now();
    let again = bench.import(&file, LEFT.0, plain).await;
    rows.insert("the same name again".into(), told(&again, started));
    let reason = again.errors.first().and_then(|e| e.details.clone());
    if again.change.is_some() || reason.is_none_or(|d| d["reason"] != "name_taken") {
        wrong.push(format!(
            "a second import of the same name: {:?}",
            again.report
        ));
    }
    evidence.set("builds", Value::Object(rows));
    (wrong, made)
}

/// Kills Studio's server, or cancels, at some points of an import (check 7). Whatever the answer says is in the
/// place must be there, and a second import never leaves two.
async fn cut_offs(bench: &Bench<'_>, evidence: &mut Evidence) -> (Vec<String>, Vec<String>) {
    let mut wrong = Vec::new();
    let mut made = Vec::new();
    let mut rows = Vec::new();
    let (file, _) = fixture("awkward_prop");
    let started = Instant::now();
    let whole = bench
        .import(&file, "BS import whole", ImportOptions::default())
        .await;
    let takes = started.elapsed();
    if whole.change.is_some() {
        made.push("BS import whole".into());
    }
    let kills = [1, 3, 5, 6, 7, 8, 9].map(|tenth| ("cut", tenth));
    let cancels = [1, 3, 5, 7, 9].map(|tenth| ("cancel", tenth));
    for (how, tenth) in kills.into_iter().chain(cancels) {
        let model = format!("BS import {how} {tenth}");
        let started = Instant::now();
        let after = takes * tenth / 10;
        let out = if how == "cancel" {
            bench.cancelled(&file, &model, after).await
        } else {
            let import = bench.import(&file, &model, ImportOptions::default());
            let kill = async {
                tokio::time::sleep(after).await;
                kill_server(bench.adapter).await;
            };
            tokio::join!(import, kill).0
        };
        let first = told(&out, started);
        let now = bench.check(&file, &model).await;
        let there = now.as_ref().map(|r| r.result);
        let agrees = match out.change {
            None => there == Ok(ModelResult::NotThere),
            Some(ChangeState::Verified) => there == Ok(ModelResult::Matches),
            _ => there.is_ok(),
        };
        let again = bench.import(&file, &model, ImportOptions::default()).await;
        let last = bench.check(&file, &model).await.map(|r| r.result);
        if !agrees || last != Ok(ModelResult::Matches) {
            wrong.push(format!(
                "{model}: answered {:?}, then {there:?}, and after another import {last:?}",
                out.change
            ));
        }
        rows.push(json!({
            "how": how, "after_tenths": tenth, "first": first,
            "there_then": there.map_err(|e| e.clone()), "again": told(&again, started),
            "there_at_the_end": last,
        }));
        made.push(model);
    }
    evidence.set(
        "cut_offs",
        json!({ "whole_ms": takes.as_millis() as u64, "rows": rows }),
    );
    (wrong, made)
}

/// How many things in Workspace have each name, and whether a part has the ID of an asset.
fn count_code(names: &[String]) -> String {
    let names = serde_json::to_string(names).unwrap();
    format!(
        "local names = game:GetService('HttpService'):JSONDecode([==[{names}]==])\n\
         local out = {{ counts = {{}}, asset_ids = {{}} }}\n\
         for i, name in names do\n\
           local n = 0\n\
           for _, c in workspace:GetChildren() do if c.Name == name then n += 1 end end\n\
           out.counts[i] = n\n\
           local model = workspace:FindFirstChild(name)\n\
           for _, d in model and model:GetDescendants() or {{}} do\n\
             if d:IsA('MeshPart') and (d.MeshId ~= '' or d.TextureID ~= '') then table.insert(out.asset_ids, d.MeshId .. ' ' .. d.TextureID) end\n\
           end\n\
         end\n\
         return game:GetService('HttpService'):JSONEncode(out)"
    )
}

fn answer(reply: &Value) -> Value {
    serde_json::from_str(reply["text"].as_str().unwrap_or("null")).unwrap_or(Value::Null)
}

/// Checks 3 to 7 but the reopening. Takes some minutes, and needs nothing from the person.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_import() {
    let mut live = Live::start("live_import").await;
    let sid = live.studio_id.clone();
    let bench = Bench {
        adapter: &live.adapter,
        studio_id: &sid,
    };
    say("live_import: building the fixture files. Don't touch Studio; it takes some minutes.");
    let (mut wrong, mut made) = builds(&bench, &mut live.evidence).await;
    say("live_import: killing Studio's MCP server during some imports, and cancelling others.");
    let (more, cut) = cut_offs(&bench, &mut live.evidence).await;
    wrong.extend(more);
    made.extend(cut);

    let raw = RawClient::start().await;
    let counted = answer(&raw.luau(&sid, "Edit", &count_code(&made)).await);
    let ones = counted["counts"].as_array().cloned().unwrap_or_default();
    if ones.len() != made.len() || ones.iter().any(|n| *n != 1) {
        wrong.push(format!("not one of each model: {ones:?}"));
    }
    // An empty list comes as [].
    if counted["asset_ids"] != json!([]) {
        wrong.push(format!("parts with asset IDs: {}", counted["asset_ids"]));
    }
    live.evidence
        .set("counted", json!({ "names": made, "found": counted }));

    // One undo takes a whole build away.
    let (file, _) = fixture("awkward_prop");
    let undone = "BS import undone".to_string();
    let built = bench.import(&file, &undone, ImportOptions::default()).await;
    let undo = "game:GetService('ChangeHistoryService'):Undo() return 'undone'";
    let undo = raw.luau(&sid, "Edit", undo).await;
    let left = bench.check(&file, &undone).await.map(|r| r.result);
    let others = answer(&raw.luau(&sid, "Edit", &count_code(&made)).await);
    live.evidence.set(
        "undo",
        json!({ "built": built.change, "undo": undo, "left": left, "others": others["counts"] }),
    );
    if built.change != Some(ChangeState::Verified) || left != Ok(ModelResult::NotThere) {
        wrong.push(format!(
            "one undo left {left:?} of a build that was {:?}",
            built.change
        ));
    }
    if others["counts"] != counted["counts"] {
        wrong.push("the undo took something else too".into());
    }

    // A playtest is refused, and left running.
    let play = |is_start: bool| json!({ "studio_id": sid, "is_start": is_start });
    let started = raw.call("start_stop_play", play(true)).await;
    let refused = bench
        .import(&file, "BS import play", ImportOptions::default())
        .await;
    let state = raw
        .call("get_studio_state", json!({ "studio_id": sid }))
        .await;
    let stopped = raw.call("start_stop_play", play(false)).await;
    let reason = refused.errors.first().and_then(|e| e.details.clone());
    live.evidence.set(
        "playtest",
        json!({ "started": started, "refused": reason, "state": state, "stopped": stopped }),
    );
    if refused.change.is_some() || reason.is_none_or(|d| d["reason"] != "not_edit") {
        wrong.push("an import during a playtest wasn't refused".into());
    }

    made.retain(|name| name != LEFT.0);
    let clean = format!(
        "for _, name in game:GetService('HttpService'):JSONDecode([==[{}]==]) do\n\
           local m = workspace:FindFirstChild(name) if m then m:Destroy() end end return 'cleaned'",
        json!(made)
    );
    let clean = raw.luau(&sid, "Edit", &clean).await;
    live.evidence.set("clean", clean);
    raw.close().await;
    live.evidence.set("wrong", json!(wrong));
    live.finish().await;
    say(&format!(
        "live_import is done. Now save the copy (File > Save), close it, open it again, and run \
         live_import_reopened. {:?} must still be in Workspace.",
        LEFT.0
    ));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Check 5: in the copy that was saved and opened again, the model is reported as empty.
#[tokio::test]
#[ignore = "needs live Studio"]
async fn live_import_reopened() {
    let mut live = Live::start("live_import_reopened").await;
    let sid = live.studio_id.clone();
    let bench = Bench {
        adapter: &live.adapter,
        studio_id: &sid,
    };
    let (file, _) = fixture(LEFT.1);
    let report = bench.check(&file, LEFT.0).await;
    live.evidence.set("report", json!(report));
    let again = bench.import(&file, LEFT.0, ImportOptions::default()).await;
    let started = Instant::now();
    live.evidence.set("again", told(&again, started));
    live.finish().await;
    let report = report.expect("the model could be read");
    assert_eq!(
        report.result,
        ModelResult::Empty,
        "{}: was the copy saved, closed and opened again?",
        report.summary
    );
    assert_eq!(again.change, None, "the shell isn't filled or doubled");
}

/// The two parts of `live_import` that need no person and no second client, on the stand-in.
#[tokio::test]
async fn the_live_import_script_runs_on_the_stand_in() {
    let studio = mock_studio::MockStudio::open();
    let adapter = fake_adapter(&["--scenario", &studio.scenario()]);
    let bench = Bench {
        adapter: &adapter,
        studio_id: "<studio-id-1>",
    };
    let folder = tempfile::tempdir().unwrap();
    let mut evidence = Evidence::new(folder.path().into(), "import", Vec::new());
    let (wrong, made) = builds(&bench, &mut evidence).await;
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(made.len(), 17);
    let cuts = tokio::time::timeout(Duration::from_secs(100), cut_offs(&bench, &mut evidence));
    let (wrong, _) = cuts.await.expect("in time");
    assert!(wrong.is_empty(), "{wrong:#?}");
    adapter.shutdown().await;
}
