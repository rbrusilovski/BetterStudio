//! The capture template itself (`luau/capture.luau`), run in the real Luau with a small stand-in for
//! Roblox around it (`standin.luau`). The fake Studio only imitates the template, so what the
//! template does with the camera, above all after BetterStudio is gone, is tested here. What real
//! Studio does is for `tests/LIVE_CAPTURE.md`.

use mlua::{Function, Lua, LuaSerdeExt as _};
use serde_json::{Value, json};

use super::{Earlier, MARK, StepAnswer, code};

/// What the stand-in's clock says at the start, in milliseconds.
const START: u64 = 1_000_000;
const HOME: [f64; 3] = [8.0, 12.0, 40.0];
const AWAY: [f64; 3] = [100.0, 50.0, 0.0];
const ELSEWHERE: [f64; 3] = [0.0, 90.0, 0.0];

struct Studio(Lua);

impl Studio {
    fn new() -> Self {
        let lua = Lua::new();
        let decode = |lua: &Lua, text: String| {
            let value: Value = serde_json::from_str(&text).unwrap();
            lua.to_value(&value)
        };
        let encode =
            |lua: &Lua, value: mlua::Value| Ok(lua.from_value::<Value>(value)?.to_string());
        let globals = lua.globals();
        globals
            .set("json_decode", lua.create_function(decode).unwrap())
            .unwrap();
        globals
            .set("json_encode", lua.create_function(encode).unwrap())
            .unwrap();
        lua.load(include_str!("standin.luau")).exec().unwrap();
        Self(lua)
    }

    /// Changes something in the stand-in.
    fn set(&self, chunk: &str) {
        self.0.load(chunk).exec().unwrap();
    }

    fn pass(&self, seconds: f64) {
        self.0
            .globals()
            .get::<Function>("pass")
            .unwrap()
            .call::<()>(seconds)
            .unwrap();
    }

    fn step(&self, step: &str, mut params: Value) -> StepAnswer {
        params["step"] = json!(step);
        let answer: String = self.0.load(code(&params)).eval().unwrap();
        let answer: StepAnswer = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer.step, step);
        answer
    }

    fn look(&self, token: &str) -> StepAnswer {
        self.step("look", json!({ "token": token }))
    }

    /// As a capture looks once it has moved the camera.
    fn look_again(&self, token: &str) -> StepAnswer {
        self.step("look", json!({ "token": token, "again": true }))
    }

    /// Moves the camera, for a run that ends 60 s after the stand-in's start.
    fn aim(&self, token: &str, position: [f64; 3]) -> StepAnswer {
        let params = json!({
            "token": token,
            "position": position,
            "look_at": [0, 5, 0],
            "ends_ms": START + 60_000,
        });
        self.step("aim", params)
    }

    /// As a capture looks right before the picture.
    fn mark(&self, token: &str) -> StepAnswer {
        self.step(
            "look",
            json!({ "token": token, "mark": token, "rows": MARK }),
        )
    }

    fn done_marked(&self, token: &str) -> Option<bool> {
        self.step("done", json!({ "mark": token })).marked
    }

    /// How many marks are on the view.
    fn marks(&self) -> usize {
        self.0.load("return #CoreGui.children").eval().unwrap()
    }

    fn done(&self, token: &str) -> StepAnswer {
        self.step("done", json!({ "token": token }))
    }

    /// Where the camera is, and its type.
    fn camera(&self) -> ([f64; 3], String) {
        let said = "return camera.CFrame.Position.X, camera.CFrame.Position.Y, \
                    camera.CFrame.Position.Z, camera.CameraType.Name";
        let (x, y, z, kind) = self.0.load(said).eval::<(f64, f64, f64, String)>().unwrap();
        ([x, y, z], kind)
    }

    fn is_home(&self) -> bool {
        self.camera() == (HOME, "Fixed".into())
    }
}

#[test]
fn a_whole_capture_moves_the_camera_and_puts_it_back() {
    let studio = Studio::new();
    let look = studio.look("a");
    assert_eq!(look.frames, Some(3.0));
    assert_eq!(look.viewport, Some([1280.0, 720.0]));
    assert_eq!(look.earlier, None);
    assert_eq!(studio.aim("a", AWAY).refused, None);
    assert_eq!(studio.camera().0, AWAY);
    let look = studio.look_again("a");
    assert_eq!(look.camera.unwrap().at().position, AWAY);
    studio.set("assert(camera.Focus.Position.Y == 5)");
    let done = studio.done("a");
    assert_eq!(
        done.camera.unwrap().at().position,
        AWAY,
        "as at the picture"
    );
    assert_eq!(done.is_back, Some(true));
    assert!(studio.is_home());
    studio.set("assert(camera.Focus.Position.Z == 38)");
    // Asked again, as after a lost answer, it changes nothing: the person may have moved it since.
    studio.set("camera.CFrame = CFrame.new(1, 2, 3)");
    assert_eq!(studio.done("a").is_back, Some(true));
    assert_eq!(studio.camera().0, [1.0, 2.0, 3.0]);
    studio.pass(100.0);
    assert_eq!(studio.camera().0, [1.0, 2.0, 3.0]);
    assert_eq!(studio.look("b").earlier, None);
}

#[test]
fn the_mark_is_drawn_whole_in_two_corners_and_taken_away() {
    let studio = Studio::new();
    studio.look("a");
    assert_eq!(studio.marks(), 0, "not before it is asked for");
    assert_eq!(studio.mark("a").no_mark, None);
    assert_eq!(studio.marks(), 1);
    // Each square, as x and y in a view of 1280 by 720, and its colour.
    let said = "local all = {}
        for _, square in CoreGui.children[1].children do
            local p, c = square.Position, square.BackgroundColor3
            assert(square.Size[2] == 24 and square.Size[4] == 24)
            table.insert(all, { p[1] * 1280 + p[2], p[3] * 720 + p[4], c[1], c[2], c[3] })
        end
        return json_encode(all)";
    let drawn: String = studio.0.load(said).eval().unwrap();
    let drawn: Vec<[i64; 5]> = serde_json::from_str(&drawn).unwrap();
    let mut expected = Vec::new();
    for (left, top) in [(20, 720 - 20 - 48), (20, 20)] {
        for (row, y) in MARK.iter().zip([top, top + 24]) {
            for ([r, g, b], x) in row.iter().zip((left..).step_by(24)) {
                expected.push([x, y, (*r).into(), (*g).into(), (*b).into()]);
            }
        }
    }
    assert_eq!(drawn, expected);
    assert_eq!(studio.done_marked("a"), Some(true));
    assert_eq!(studio.marks(), 0);
    assert_eq!(studio.done_marked("a"), Some(false), "gone by now");
}

#[test]
fn a_mark_that_nobody_takes_away_goes_by_itself_or_with_the_next_look() {
    let studio = Studio::new();
    studio.mark("a");
    studio.pass(9.0);
    assert_eq!(studio.marks(), 1);
    studio.pass(2.0);
    assert_eq!(studio.marks(), 0);

    let studio = Studio::new();
    studio.set("studio.threads = false");
    studio.mark("a");
    studio.pass(60.0);
    assert_eq!(studio.marks(), 1);
    studio.look("b");
    assert_eq!(studio.marks(), 0);

    // The old one's end doesn't take the next one's mark away.
    let studio = Studio::new();
    studio.mark("a");
    studio.pass(8.0);
    studio.mark("b");
    studio.pass(4.0);
    assert_eq!(studio.done_marked("b"), Some(true));
}

#[test]
fn a_mark_that_isnt_surely_there_isnt_claimed() {
    let studio = Studio::new();
    studio.set("studio.locked = true");
    let look = studio.mark("a");
    assert!(look.no_mark.unwrap().contains("CoreGui is locked"));
    assert_eq!(look.frames, Some(3.0), "the picture can still be taken");
    assert_eq!(studio.done_marked("a"), Some(false));

    for meddles in [
        "CoreGui.children[1].Enabled = false",
        "CoreGui.children[1]:Destroy()",
        "CoreGui.children[1].children[1]:Destroy()",
        "CoreGui.children[1]:SetAttribute('Token', 'b')",
    ] {
        let studio = Studio::new();
        studio.mark("a");
        studio.set(meddles);
        assert_eq!(studio.done_marked("a"), Some(false), "{meddles}");
        assert_eq!(studio.marks(), 0, "{meddles}");
    }
}

#[test]
fn a_lost_capture_is_put_back_by_the_next_one() {
    for threads in [true, false] {
        let studio = Studio::new();
        studio.set(&format!("studio.threads = {threads}"));
        studio.look("lost");
        studio.aim("lost", AWAY);
        // The next one is from another camera, and lost too.
        assert_eq!(studio.look("second").earlier, Some(Earlier::PutBack));
        assert!(studio.is_home());
        studio.aim("second", ELSEWHERE);
        assert_eq!(studio.camera().0, ELSEWHERE);
        // The third has no camera: it shows the person's.
        let look = studio.look("third");
        assert_eq!(look.earlier, Some(Earlier::PutBack));
        assert_eq!(look.camera.unwrap().at().position, HOME);
        assert!(studio.is_home());
    }
}

#[test]
fn a_lost_capture_is_put_back_by_the_end_of_its_run() {
    let studio = Studio::new();
    studio.look("lost");
    studio.pass(45.0);
    studio.aim("lost", AWAY);
    studio.pass(10.0);
    assert_eq!(studio.camera().0, AWAY);
    // 60 s after the start, not after the move.
    studio.pass(5.0);
    assert!(studio.is_home());
    assert_eq!(studio.look("next").earlier, Some(Earlier::ByItself));
    assert_eq!(studio.look("after").earlier, None, "said once");
}

#[test]
fn a_move_that_comes_too_late_never_happens() {
    // After done, as when a cancel overtakes it.
    let studio = Studio::new();
    studio.look("a");
    assert_eq!(studio.done("a").is_back, Some(true));
    assert_eq!(studio.aim("a", AWAY).refused.as_deref(), Some("too_late"));
    assert!(studio.is_home());
    // After the run's time.
    studio.look("b");
    studio.pass(61.0);
    assert_eq!(studio.aim("b", AWAY).refused.as_deref(), Some("too_late"));
    assert!(studio.is_home());
}

#[test]
fn a_studio_that_keeps_nothing_between_chunks_never_has_its_camera_moved() {
    let studio = Studio::new();
    studio.look("a");
    studio.set("_G.BetterStudioCapture1 = nil; shared.BetterStudioCapture1 = nil");
    assert_eq!(studio.aim("a", AWAY).refused.as_deref(), Some("not_kept"));
    assert!(studio.is_home());
    // Either of the two is enough.
    studio.look("b");
    studio.set("_G.BetterStudioCapture1 = nil");
    assert_eq!(studio.aim("b", AWAY).refused, None);
    assert_eq!(studio.done("b").is_back, Some(true));
}

/// It was there for `aim`, and then it is gone: whether the camera is back can't be known.
#[test]
fn a_studio_that_forgets_the_move_is_never_said_to_be_back() {
    let forget = "_G.BetterStudioCapture1 = nil; shared.BetterStudioCapture1 = nil";
    for looks_again in [false, true] {
        let studio = Studio::new();
        studio.look("a");
        studio.aim("a", AWAY);
        studio.set(forget);
        if looks_again {
            studio.look_again("a");
        }
        // Nor when it is asked again.
        assert_eq!(studio.done("a").is_back, Some(false));
        assert_eq!(studio.done("a").is_back, Some(false));
        assert_eq!(studio.camera().0, AWAY);
        // What is left in Studio of that run still puts it back.
        studio.pass(61.0);
        assert!(studio.is_home());
    }
}

/// As if a playtest's own scripts could reach what is kept: none of their code runs in a step, and
/// what they broke counts as gone.
#[test]
fn what_is_kept_is_checked_before_it_is_used() {
    let trap = "local trap = function() error('this ran') end; \
                local trapped = { __index = trap, __newindex = trap, __iter = trap, __len = trap }; \
                local kept = _G.BetterStudioCapture1; ";
    for broken in [
        "setmetatable(kept, trapped)",
        "setmetatable(kept.captures, trapped)",
        "setmetatable(kept.moved, trapped)",
        "setmetatable(kept.moved.was, trapped)",
        "kept.moved.was = 1",
        "kept.moved.was.cframe[3] = 'x'",
        "kept.moved.camera = setmetatable({}, trapped)",
        "kept.captures = nil",
        "table.freeze(kept)",
    ] {
        let studio = Studio::new();
        studio.look("a");
        studio.aim("a", AWAY);
        studio.set(&format!("{trap}{broken}"));
        assert_eq!(studio.done("a").is_back, Some(false), "{broken}");
        assert_eq!(studio.look("b").refused, None, "{broken}");
        studio.pass(61.0);
    }
    // Nor does a trap on the shared tables themselves.
    let studio = Studio::new();
    studio.set(&format!("{trap}setmetatable(shared, trapped)"));
    studio.look("a");
    assert_eq!(studio.aim("a", AWAY).refused, None);
    assert_eq!(studio.done("a").is_back, Some(true));
}

/// Setting the camera can run a game's handler at once, in the middle of a step.
#[test]
fn a_games_handler_in_the_middle_of_a_step_runs_nothing_more_in_it() {
    let handler = "ran = false
        local trap = function() ran = true end
        local trapped = { __index = trap, __newindex = trap, __iter = trap, __len = trap, __eq = trap }
        function studio.changed()
            local kept = rawget(_G, 'BetterStudioCapture1')
            local moved = rawget(kept, 'moved')
            local was = moved and rawget(moved, 'was')
            for _, at in { rawget(kept, 'captures') or {}, was or {}, moved or {}, kept } do
                table.clear(at)
                setmetatable(at, trapped)
            end
        end";
    for ends in ["done", "next", "time", "aim", "aim fails"] {
        let studio = Studio::new();
        studio.look("a");
        let in_aim = ends.starts_with("aim");
        if ends == "aim fails" {
            studio.set("studio.stumbles = 'Focus'");
        }
        if in_aim {
            studio.set(handler);
        }
        studio.aim("a", AWAY);
        if !in_aim {
            studio.set(handler);
        }
        match ends {
            "done" => assert_eq!(studio.done("a").is_back, Some(true)),
            "next" => assert_eq!(studio.look("b").earlier, Some(Earlier::PutBack)),
            "time" => studio.pass(61.0),
            _ => assert_eq!(studio.done("a").is_back, Some(false), "{ends}"),
        }
        assert_eq!(studio.is_home(), !in_aim, "{ends}");
        studio.pass(61.0);
        studio.look("c");
        studio.set("assert(not ran)");
    }
}

/// What an old daemon still had under way when this one started.
#[test]
fn another_captures_late_look_spoils_nothing() {
    let studio = Studio::new();
    studio.look("new");
    studio.look("old");
    assert_eq!(studio.aim("new", AWAY).refused, None);
    assert_eq!(studio.done("new").is_back, Some(true));
    assert!(studio.is_home());
}

#[test]
fn a_playtests_camera_is_never_left_locked() {
    let nudge = "camera.CFrame = CFrame.new(1, 2, 3)";
    for ends in ["done", "next", "time"] {
        let studio = Studio::new();
        studio.set("studio.edit = false; camera.CameraType = Enum.CameraType.Custom");
        studio.look("a");
        studio.aim("a", AWAY);
        assert_eq!(studio.camera().1, "Scriptable");
        // The game's own script moves it on.
        studio.set(nudge);
        match ends {
            "done" => assert_eq!(studio.done("a").is_back, Some(true)),
            "next" => assert_eq!(studio.look("b").earlier, Some(Earlier::LeftThere)),
            _ => studio.pass(61.0),
        }
        assert_eq!(studio.camera().1, "Custom", "{ends}");
        // done knows whose move it undoes; the others leave the camera where it is.
        let expected = if ends == "done" {
            HOME
        } else {
            [1.0, 2.0, 3.0]
        };
        assert_eq!(studio.camera().0, expected, "{ends}");
    }
}

#[test]
fn a_person_who_moved_the_camera_since_keeps_it() {
    let studio = Studio::new();
    studio.look("lost");
    studio.aim("lost", AWAY);
    studio.set("camera.CFrame = CFrame.new(1, 2, 3)");
    studio.pass(61.0);
    assert_eq!(studio.camera(), ([1.0, 2.0, 3.0], "Fixed".into()));
    assert_eq!(studio.look("next").earlier, Some(Earlier::LeftThere));
}

#[test]
fn a_camera_that_cant_be_moved_or_put_back_is_said() {
    let studio = Studio::new();
    studio.look("a");
    studio.set("studio.stuck = true");
    assert_eq!(studio.aim("a", AWAY).refused.as_deref(), Some("cant_aim"));
    studio.set("studio.stuck = false");
    assert_eq!(studio.done("a").is_back, Some(true));

    studio.look("b");
    studio.aim("b", AWAY);
    // Without a word, or with an error.
    studio.set("studio.deaf = true");
    assert_eq!(studio.done("b").is_back, Some(false));
    studio.set("studio.deaf = false; studio.stuck = true");
    assert_eq!(studio.done("b").is_back, Some(false));
    assert_eq!(studio.look("c").earlier, Some(Earlier::NotBack));
    assert_eq!(
        studio.aim("c", ELSEWHERE).refused.as_deref(),
        Some("too_late")
    );
    // Once it can, it is.
    studio.set("studio.stuck = false");
    assert_eq!(studio.look("d").earlier, Some(Earlier::PutBack));
    assert!(studio.is_home());
}

/// The move fails halfway: the camera goes back at once, without waiting for done.
#[test]
fn a_move_that_fails_halfway_is_undone_at_once() {
    let studio = Studio::new();
    studio.look("a");
    studio.set("studio.stumbles = 'Focus'");
    assert_eq!(studio.aim("a", AWAY).refused.as_deref(), Some("cant_aim"));
    assert!(studio.is_home());
}

/// Something closed this capture before its done, and left the camera where the person had moved it.
#[test]
fn a_camera_left_where_the_person_moved_it_is_not_said_to_be_back() {
    for by_the_next in [true, false] {
        let studio = Studio::new();
        studio.look("a");
        studio.aim("a", AWAY);
        studio.set("camera.CFrame = CFrame.new(1, 2, 3)");
        if by_the_next {
            studio.look("b");
        } else {
            studio.pass(61.0);
        }
        assert_eq!(studio.done("a").is_back, Some(false));
        assert_eq!(studio.camera().0, [1.0, 2.0, 3.0]);
    }
}

#[test]
fn frames_are_counted_and_not_waited_for_long() {
    let studio = Studio::new();
    let since = |studio: &Studio| studio.0.load("return os.clock()").eval::<f64>().unwrap();
    studio.set("studio.draws = false");
    let start = since(&studio);
    assert_eq!(studio.look("a").frames, Some(0.0));
    assert!(since(&studio) - start < 1.2);
    studio.set("studio.counts = false");
    assert_eq!(studio.look("b").frames, None);
    studio.set("workspace.CurrentCamera = nil");
    assert_eq!(studio.look("c").refused.as_deref(), Some("no_camera"));
}

#[test]
fn a_view_straight_down_has_an_up() {
    let studio = Studio::new();
    studio.look("a");
    let params = json!({
        "token": "a",
        "position": [0, 90, 0],
        "look_at": [0, 0, 0],
        "ends_ms": START + 60_000,
    });
    let camera = studio.step("aim", params).camera.unwrap().at();
    assert_eq!(camera.direction, [0.0, -1.0, 0.0]);
}

/// Whether Studio's count rose and fell by exactly the mark. It must never say so of a mark that Studio
/// didn't draw, whatever the game draws meanwhile.
#[test]
fn a_mark_counts_as_drawn_only_if_studios_own_count_shows_it() {
    let counted = |setup: &str| {
        let studio = Studio::new();
        studio.set("studio.edit = false");
        studio.set(setup);
        let look = studio.mark("a");
        let done = studio.step("done", json!({ "mark": "a" }));
        assert_eq!(done.marked, Some(true), "{setup}");
        assert_eq!(studio.marks(), 0, "{setup}");
        (look.counted, done.counted)
    };
    let (yes, no) = (Some(true), Some(false));
    assert_eq!(counted(""), (yes, yes));
    assert_eq!(counted("studio.drawn = 700"), (yes, yes));
    assert_eq!(counted("studio.lags = 3"), (yes, yes), "it says so late");
    assert_eq!(counted("studio.uncounted = true"), (None, None));
    assert_eq!(counted("studio.coreOff = true"), (no, no));
    // The game's own interface changes all the time, by as much as the mark could be.
    for off in [true, false] {
        for _ in 0..200 {
            let busy = "studio.drawn = function() return 2 * math.random(0, 116) end";
            let found = counted(&format!("studio.coreOff = {off}; {busy}"));
            assert_ne!(found, (yes, yes), "off: {off}");
        }
    }
    // Or once, just as the mark comes or goes: the next number is another one.
    let once = "studio.coreOff = true
        local reads = 0
        studio.drawn = function() reads += 1; return if reads > 1 then 32 + 2 * 50 else 0 end";
    let both = (0..200).filter(|_| counted(once) == (yes, yes)).count();
    assert_eq!(both, 0);

    let studio = Studio::new();
    assert_eq!(studio.mark("a").counted, None, "in Edit");
    let squares = "return #CoreGui.children[1].children";
    assert_eq!(studio.0.load(squares).eval::<usize>().unwrap(), 16);
}

/// Otherwise a game could look like the mark by drawing the same each time.
#[test]
fn a_mark_has_another_number_of_squares_each_time() {
    let studio = Studio::new();
    studio.set("studio.edit = false");
    let numbers: std::collections::BTreeSet<usize> = (0..50)
        .map(|_| {
            studio.mark("a");
            let squares = "return #CoreGui.children[1].children";
            studio.0.load(squares).eval().unwrap()
        })
        .collect();
    assert!(numbers.len() > 20, "{numbers:?}");
    assert!(numbers.iter().all(|squares| (17..=116).contains(squares)));
}

/// Too much is safe, too little isn't: what it says is what keeps a hidden view from passing.
#[test]
fn how_much_a_playtests_own_interface_covers_is_counted() {
    let covered = |drawn: &str| {
        let studio = Studio::new();
        studio.set("studio.edit = false");
        studio.set(&format!(
            "local gui = shows(PlayerGui, 'ScreenGui', 0, 0, 1280, 720)\n{drawn}"
        ));
        let before = studio.mark("a").covered;
        let after = studio.step("done", json!({ "mark": "a" })).covered;
        assert_eq!(before, after, "{drawn}");
        before
    };
    for (drawn, share) in [
        ("", 0.0),
        ("shows(gui, 'Frame', 0, 0, 1280, 720)", 1.0),
        ("shows(gui, 'Frame', 0, 0, 640, 720)", 0.5),
        // Twice the same place counts once, and what is off the view doesn't.
        (
            "for _ = 1, 3 do shows(gui, 'Frame', -640, 0, 1280, 720) end",
            0.5,
        ),
        (
            "shows(gui, 'Frame', 0, 0, 1280, 720, { Visible = false })",
            0.0,
        ),
        (
            "gui.Enabled = false; shows(gui, 'Frame', 0, 0, 1280, 720)",
            0.0,
        ),
        // In something that isn't shown, or in a folder.
        (
            "shows(shows(gui, 'Frame', 0, 0, 9, 9, { Visible = false }), 'Frame', 0, 0, 1280, 720)",
            0.0,
        ),
        (
            "shows(shows(gui, 'Folder', 0, 0, 0, 0), 'Frame', 0, 0, 1280, 720)",
            1.0,
        ),
    ] {
        assert_eq!(covered(drawn), Some(share), "{drawn}");
    }
    // See-through: only what holds other things draws nothing.
    for (class, also, share) in [
        ("Frame", "", 0.0),
        ("TextButton", "", 0.0),
        ("TextLabel", "Text = 'Shop'", 1.0),
        ("TextBox", "", 1.0),
        // It can have its picture from more than one property.
        ("ImageLabel", "", 1.0),
        ("ViewportFrame", "", 1.0),
    ] {
        let drawn = format!(
            "shows(gui, '{class}', 0, 0, 1280, 720, {{ BackgroundTransparency = 1, {also} }})"
        );
        assert_eq!(covered(&drawn), Some(share), "{drawn}");
    }
    // What else draws, also out of its own object: an object of a tenth by a tenth, all see-through.
    let small = |also: &str, inside: &str| {
        covered(&format!(
            "local small = shows(gui, 'TextLabel', 576, 300, 128, 90, {{ BackgroundTransparency = 1, {also} }})
            {inside}"
        ))
    };
    assert_eq!(small("", ""), Some(0.0));
    for inside in [
        "has(small, 'UICorner')",
        "has(small, 'UIListLayout')",
        "has(small, 'UISizeConstraint')",
        "has(small, 'UIScale', { Scale = 4 })",
        "has(small, 'UIStroke', { Thickness = 9, Enabled = false })",
        "has(small, 'UIStroke', { Thickness = 9, Transparency = 1 })",
        "has(small, 'UIShadow', { Enabled = false })",
        "has(small, 'Path2D', { Visible = false })",
        "has(small, 'LocalScript')",
        "shows(PlayerGui, 'BillboardGui', 0, 0, 0, 0)",
    ] {
        assert_eq!(small("", inside), Some(0.0), "{inside}");
    }
    for (inside, least) in [
        ("has(small, 'UIStroke', { Thickness = 1 })", 0.01),
        // As far as 100 more each way, or half the object.
        ("has(small, 'UIStroke', { Thickness = 100 })", 0.09),
        (
            "has(small, 'UIStroke', { Thickness = 1, StrokeSizingMode = 'ScaledSize' })",
            0.1,
        ),
        (
            "has(small, 'UIStroke', { BorderOffset = { Scale = 0, Offset = 100 } })",
            0.09,
        ),
        (
            "has(small, 'UIShadow', { BlurRadius = { Scale = 0, Offset = 100 } })",
            0.09,
        ),
        (
            "has(small, 'UIShadow', { Spread = { X = { Scale = 0, Offset = 0 }, Y = { Scale = 1, Offset = 0 } } })",
            0.1,
        ),
        (
            "has(small, 'UIShadow', { Offset = { X = { Scale = 0, Offset = -100 }, Y = { Scale = 0, Offset = 0 } } })",
            0.03,
        ),
    ] {
        let share = small("", inside).unwrap();
        assert!(share >= least, "{inside}: {share}");
    }
    // Text wider than its object, and a border.
    let text = small("Text = 'Shop', TextBounds = { X = 1400, Y = 20 }", "");
    assert_eq!(text, Some(1.0));
    let border = "shows(gui, 'Frame', 600, 300, 9, 9, { BorderSizePixel = 1280 })";
    assert_eq!(covered(border), Some(1.0));
    // Nobody can say how far these reach, or whether Studio draws them there.
    for unknown in [
        "has(small, 'Path2D')",
        "has(gui, 'Path2D')",
        "has(small, 'UINew')",
        "has(small, 'UIScale', { Scale = 5 })",
        "has(gui, 'UIScale', { Scale = 5 })",
        "shows(shows(PlayerGui, 'SurfaceGui', 0, 0, 0, 0), 'Frame', 0, 0, 9, 9)",
        "shows(shows(PlayerGui, 'BillboardGui', 0, 0, 0, 0), 'Frame', 0, 0, 9, 9)",
    ] {
        assert_eq!(small("", unknown), None, "{unknown}");
    }
    // Turned, it may reach further. What touches a part of the view counts for all of that part.
    let turned = "shows(gui, 'Frame', 240, 260, 800, 200, { AbsoluteRotation = 45 })";
    assert!(covered(turned).unwrap() > 0.6);
    assert!(covered("shows(gui, 'Frame', 100, 100, 1, 1)").unwrap() > 0.0);
    // Far too much to read, and nothing to read: nobody can say.
    let many = "for _ = 1, 20001 do shows(gui, 'Frame', 0, 0, 1, 1) end";
    assert_eq!(covered(many), None);
    assert_eq!(covered("gui.children[1] = false"), None);

    let studio = Studio::new();
    assert_eq!(studio.mark("a").covered, None, "in Edit");
}
