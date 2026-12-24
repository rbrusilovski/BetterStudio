//! Stage check 13 of roadmap 2B, as far as the store goes: which tools a use may run, and what its
//! report says of them.

mod support;

use betterstudio_protocol::{OperationError, SideEffects};
use betterstudio_skill_store::AllowedTool;
use support::{World, id, make, reason, world};

fn allow(
    world: &World,
    use_id: &str,
    skill: Option<&str>,
    tool: &str,
    changes: bool,
) -> Result<AllowedTool, OperationError> {
    let skill = skill.map(id);
    let store = world.store();
    store.allow_tool(use_id, skill.as_ref(), tool, changes)
}

/// A computer with a tool that looks and one that changes something.
fn with_tools(skills: &[&support::Make]) -> World {
    let mut world = world(skills);
    world.operation("mesh.look", 1, &[], &["saved_answers"]);
    world.operation("model.build", 1, &[], &["model"]);
    let built = world.computer.operations.last_mut().unwrap();
    built.side_effects = SideEffects::ChangesProject;
    world
}

#[test]
fn a_use_runs_the_tools_its_skills_declare() {
    let main = make("alpha", "1.0.0")
        .tool("mesh.look", &[1], false)
        .tool("model.build", &[1], false)
        .list("changes", &["saved_answers", "model"])
        .needs("beta", "1.0.0", "2.0.0", false);
    let beta = make("beta", "1.0.0")
        .tool("mesh.look", &[1], false)
        .list("changes", &["saved_answers"]);
    let world = with_tools(&[&main, &beta]);
    world.install("beta").unwrap();
    world.install("alpha").unwrap();
    let entry = world.store().start_use(&id("alpha")).unwrap();
    let use_id = &entry.use_id;
    let before = entry.text.split("# Zqx").next().unwrap();
    assert!(before.contains("skills run <use> <tool>"), "{before}");
    assert!(before.contains("`skills.run_change`"), "{before}");

    let look = allow(&world, use_id, None, "mesh.look", false).unwrap();
    assert_eq!(
        (look.skill.as_str(), look.name.as_str()),
        ("alpha", "mesh.look")
    );
    assert_eq!(look.version, support::version("1.0.0"));
    assert!(look.choice.tested && !look.choice.changes);
    let build = allow(&world, use_id, None, "model.build", true).unwrap();
    assert!(build.choice.changes);
    let betas = allow(&world, use_id, Some("beta"), "mesh.look", false).unwrap();
    assert_eq!(betas.skill, id("beta"));

    // Each kind of tool has its own command, which needs another access.
    for (tool, changes, right) in [
        ("mesh.look", true, "`skills.run` (`skills run` on"),
        (
            "model.build",
            false,
            "`skills.run_change` (`skills run-change` on",
        ),
    ] {
        let err = allow(&world, use_id, None, tool, changes).unwrap_err();
        assert_eq!(reason(&err), "other_command");
        assert!(err.message.contains(right), "{err:?}");
    }
    // What one skill declares, another doesn't have.
    for (skill, tool, why) in [
        (Some("beta"), "model.build", "undeclared_tool"),
        (None, "mesh.other", "undeclared_tool"),
        (Some("gamma"), "mesh.look", "unknown_skill"),
    ] {
        for changes in [false, true] {
            let err = allow(&world, use_id, skill, tool, changes).unwrap_err();
            assert_eq!(reason(&err), why, "{tool}");
        }
    }
    let err = allow(&world, "nothing", None, "mesh.look", false).unwrap_err();
    assert_eq!(reason(&err), "not_a_use");

    let store = world.store();
    assert!(store.report_use(use_id).unwrap().called.is_empty());
    for (tool, tokens) in [(&look, 10), (&betas, 5), (&look, 7), (&build, 1)] {
        store.count_call(use_id, tool, tokens).unwrap();
    }
    let report = store.report_use(use_id).unwrap();
    let called: Vec<_> = (report.called.iter())
        .map(|called| {
            (
                called.skill.as_str(),
                called.tool.as_str(),
                called.calls,
                called.tokens,
            )
        })
        .collect();
    assert_eq!(
        called,
        [
            ("alpha", "mesh.look", 2, 17),
            ("beta", "mesh.look", 1, 5),
            ("alpha", "model.build", 1, 1),
        ]
    );
    // No limit counts them.
    assert_eq!(report.used(true), entry.tokens);
    assert_eq!(report.used(false), 0);
}

/// What the skill says and what the tool says are compared at every run: BetterStudio may have got
/// another version of the tool since the use began.
#[test]
fn a_tool_that_needs_or_changes_more_than_is_declared_is_refused() {
    let main = make("alpha", "1.0.0")
        .tool("mesh.look", &[1], false)
        .list("changes", &["saved_answers"]);
    let mut world = with_tools(&[&main]);
    world.install("alpha").unwrap();
    let use_id = world.store().start_use(&id("alpha")).unwrap().use_id;
    allow(&world, &use_id, None, "mesh.look", false).unwrap();
    world.computer.needs.insert("blender".into(), None);
    for (needs, changes, more) in [
        (&["blender"][..], &["saved_answers"][..], "`blender`"),
        (&[], &["saved_answers", "camera_moved"], "`camera_moved`"),
    ] {
        world.computer.operations.clear();
        world.operation("mesh.look", 1, needs, changes);
        let err = allow(&world, &use_id, None, "mesh.look", false).unwrap_err();
        assert_eq!(reason(&err), "undeclared");
        assert!(err.message.contains(more), "{err:?}");
    }
    world.computer.operations.clear();
    let err = allow(&world, &use_id, None, "mesh.look", false).unwrap_err();
    assert_eq!(reason(&err), "tool_missing");
    // It changes something now, so the command that only reads never runs it.
    world.operation("mesh.look", 1, &[], &["saved_answers"]);
    world.computer.operations[0].side_effects = SideEffects::ChangesProject;
    let err = allow(&world, &use_id, None, "mesh.look", false).unwrap_err();
    assert_eq!(reason(&err), "other_command");
}

/// The version that the use began with says what may run, not the one that the project has by now.
#[test]
fn an_update_meanwhile_gives_a_use_no_more_tools() {
    let one = make("alpha", "1.0.0");
    let two = make("alpha", "2.0.0")
        .tool("model.build", &[1], false)
        .list("changes", &["model"]);
    let world = with_tools(&[&one, &two]);
    let store = world.store();
    store
        .install(&id("alpha"), Some(support::version("1.0.0")), false)
        .unwrap();
    let use_id = store.start_use(&id("alpha")).unwrap().use_id;
    world.update(&["alpha"]).unwrap();
    let err = allow(&world, &use_id, None, "model.build", true).unwrap_err();
    assert_eq!(reason(&err), "undeclared_tool");
    assert!(err.message.ends_with("It declares: none"), "{err:?}");
    let newer = store.start_use(&id("alpha")).unwrap().use_id;
    allow(&world, &newer, None, "model.build", true).unwrap();
}

/// A use that an earlier BetterStudio began, whose file says nothing of tools, goes on.
#[test]
fn a_use_from_before_tools_could_be_called_goes_on() {
    let main = make("alpha", "1.0.0")
        .tool("mesh.look", &[1], false)
        .list("changes", &["saved_answers"]);
    let world = with_tools(&[&main]);
    world.install("alpha").unwrap();
    let store = world.store();
    let use_id = store.start_use(&id("alpha")).unwrap().use_id;
    let file = world
        .project()
        .join(format!(".betterstudio/skill-uses/{use_id}.json"));
    let mut old: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let called = old.as_object_mut().unwrap().remove("called");
    assert_eq!(called, Some(serde_json::json!([])));
    std::fs::write(&file, old.to_string()).unwrap();
    assert!(store.report_use(&use_id).unwrap().called.is_empty());
    let look = allow(&world, &use_id, None, "mesh.look", false).unwrap();
    store.count_call(&use_id, &look, 3).unwrap();
    assert_eq!(store.report_use(&use_id).unwrap().called[0].calls, 1);
}
