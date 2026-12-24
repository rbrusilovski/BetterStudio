//! The fake Studio's 3D view (roadmap 2A): the camera of the place being edited and of a playtest's
//! player, the capture template's steps on them, and `screen_capture`. The cameras are in the world
//! file, so they outlive the process as Studio's outlive its MCP server.
//!
//! The answers' shape is `screen_capture`'s as the 0.2 spike saw it (one JPEG, no text). A picture
//! shows one scene from where the camera starts and another from anywhere else, so a test can tell
//! which camera it was taken with. Pictures and templates here are made up, but for four pictures from
//! real Studio: `hidden.jpg`, `real.jpg`, and `hidden_marked.jpg` and `menu_marked.jpg` with a trial of
//! the mark, at the bottom left only. Their pixels are Studio's. The files also hold a signed label
//! that says Claude provided them, added when they were handed over.
//!
//! Logs `luau capture <step>`, `camera <x>, <y>, <z>` whenever a camera is somewhere else than
//! before, `mark put` and `mark taken`, and `picture <Edit or Client>`.
//!
//! `capture=<what>` (repeatable):
//! - The picture: `hidden` (what real Studio 0.751 on macOS gave with a script tab in front: white,
//!   with only the view cube), `hidden_notice` (made up: dark, with the cube and a
//!   plugin's notice, as real Studio gave it), `real` (what it gave of the fixture place), `blank`, `truncated`,
//!   `menu` (a full-screen menu on a shown view), `menu_hidden` (on a hidden one), `night`,
//!   `garbage` (no picture at all), `bad_base64`, `png`, `none`, `two`, `error`.
//! - The view: `not_drawing`, `frames_unknown` (they can't be counted), `no_camera`, `other_view`
//!   (a playtest showing the server's side), `ignores_aim` (the camera stays where it was),
//!   `aim_errors` (the chunk moves the camera and then fails), `stuck` (it can't be put back), `silent_on_back` (`done` doesn't say whether it is),
//!   `forgets` (nothing is kept between chunks), `forgets_the_move` (nor what `aim` kept), `other_viewport` (a square one),
//!   `small_view` (360 by 300), `narrow_view` (300 by 720), `thin_view` (150 by 720), `shrinks` (small once the camera was moved).
//! - BetterStudio's mark, which a picture has only of a hidden view (`hidden`, `hidden_notice`,
//!   `menu_hidden`): `no_mark` (it can't be drawn), `mark_goes` (something else takes it away),
//!   `mark_unseen` (it is there, but Studio doesn't draw it).
//! - A playtest's own interface: `menu` and `menu_hidden` cover the view, `cover_unknown` can't be read.
//!   `menu_opens` and `menu_closes` as the picture is taken.
//!   Studio's count of what it draws shows the mark, but for `mark_unseen`, `rise_lost` and `fall_lost`.
//! - Something happens as the picture is taken: `person_moves` (the camera), `play_begins`,
//!   `play_ends`, `play_ends_early` (already as the capture first looks), `closes` (the place), `other_place` (another place is open).
//!
//! The fake only imitates the template; the template itself is tested in
//! `src/capture/template_tests.rs`.

use serde_json::{Value, json};

use super::Fake;

const SCENE: &[u8] = include_bytes!("../fixtures/pictures/scene.jpg");
const SCENE_PNG: &[u8] = include_bytes!("../fixtures/pictures/scene.png");
const ELSEWHERE: &[u8] = include_bytes!("../fixtures/pictures/elsewhere.jpg");
const HIDDEN: &[u8] = include_bytes!("../fixtures/pictures/hidden.jpg");
const HIDDEN_NOTICE: &[u8] = include_bytes!("../fixtures/pictures/hidden_notice.jpg");
const HIDDEN_MARKED: &[u8] = include_bytes!("../fixtures/pictures/hidden_marked.jpg");
const MENU: &[u8] = include_bytes!("../fixtures/pictures/menu.jpg");
const MENU_MARKED: &[u8] = include_bytes!("../fixtures/pictures/menu_marked.jpg");
const NIGHT: &[u8] = include_bytes!("../fixtures/pictures/night.jpg");
const REAL: &[u8] = include_bytes!("../fixtures/pictures/real.jpg");
const BLANK: &[u8] = include_bytes!("../fixtures/pictures/blank.jpg");

/// Where both cameras start: `CFrame:GetComponents()`, looking along -z.
const HOME: [f64; 12] = [8.0, 12.0, 40.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

/// One view's camera, as the template reads it.
fn home(camera_type: &str) -> Value {
    json!({
        "cframe": HOME,
        "focus": [8.0, 12.0, 38.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        "camera_type": camera_type,
        "field_of_view": 70.0,
    })
}

/// The two views' cameras, and what became of the place.
pub struct Cameras {
    edit: Value,
    client: Value,
    /// What the template keeps between chunks, for the edit view and the player's: `captures`,
    /// `moved` (`token`, `was`, `aimed`, `ends_ms`) and `came_home`.
    kept: [Value; 2],
    /// The token of the capture whose mark is on the edit view and the player's.
    marks: [Option<Value>; 2],
    /// `capture=closes` has happened.
    pub closed: bool,
    /// `capture=other_place` has happened.
    other_place: bool,
}

impl Default for Cameras {
    fn default() -> Self {
        Self {
            edit: home("Fixed"),
            client: home("Custom"),
            kept: [json!({}), json!({})],
            marks: [None, None],
            closed: false,
            other_place: false,
        }
    }
}

impl Cameras {
    pub fn load(saved: &Value) -> Self {
        let mut cameras = Self::default();
        if saved.is_object() {
            cameras.edit = saved["edit"].clone();
            cameras.client = saved["client"].clone();
            cameras.kept = [0, 1].map(|view| saved["kept"][view].clone());
        }
        cameras
    }

    pub fn save(&self) -> Value {
        json!({ "edit": self.edit, "client": self.client, "kept": self.kept })
    }

    fn view(&mut self, client: bool) -> &mut Value {
        if client {
            &mut self.client
        } else {
            &mut self.edit
        }
    }
}

/// `CFrame.lookAt(from, to)`'s components.
fn look_at(from: &Value, to: &Value) -> Vec<f64> {
    // As Studio stores a Vector3: in float32.
    let point = |v: &Value| [0, 1, 2].map(|i| f64::from(v[i].as_f64().unwrap() as f32));
    let (from, to) = (point(from), point(to));
    let unit = |v: [f64; 3]| {
        let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| x / long)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let back = unit([0, 1, 2].map(|i| from[i] - to[i]));
    let up = if back[1].abs() > 0.9999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let right = unit(cross(up, back));
    let up = cross(back, right);
    let rows = [0, 1, 2].map(|i| [right[i], up[i], back[i]]);
    from.into_iter().chain(rows.concat()).collect()
}

/// Whether two sets of components are the same place and turn, as the template's `isAt` has it.
fn is_at(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    (0..12).all(|i| (number(&a[i]) - number(&b[i])).abs() <= 0.001)
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let bits = (0..3).fold(0_u32, |all, i| {
            all << 8 | u32::from(three.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            if i <= three.len() {
                out.push(LETTERS[(bits >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

impl Fake {
    /// Whether the scenario carries `capture=<what>`.
    pub fn capture(&self, what: &str) -> bool {
        self.options.capture.iter().any(|c| c == what)
    }

    fn set_camera(&mut self, client: bool, camera: Value) {
        let at = &camera["cframe"];
        if !is_at(at, &self.cameras.view(client)["cframe"]) {
            self.log(&format!("camera {}, {}, {}", at[0], at[1], at[2]));
        }
        *self.cameras.view(client) = camera;
    }

    /// Puts the camera back as the template does, and says what became of it.
    fn put_back(&mut self, client: bool, always: bool) -> &'static str {
        if self.capture("stuck") {
            return "not_back";
        }
        let kept = &mut self.cameras.kept[usize::from(client)];
        let moved = kept["moved"].take();
        let mut camera = self.cameras.view(client).clone();
        let to_its_place = always || is_at(&camera["cframe"], &moved["aimed"]);
        let state = if to_its_place { "closed" } else { "left_there" };
        let kept = &mut self.cameras.kept[usize::from(client)];
        kept["captures"][moved["token"].as_str().expect("a token")] = json!(state);
        if to_its_place {
            camera = moved["was"].clone();
        }
        camera["camera_type"] = moved["was"]["camera_type"].clone();
        self.set_camera(client, camera);
        if to_its_place {
            "put_back"
        } else {
            "left_there"
        }
    }

    fn take_mark(&mut self, client: bool) -> Option<Value> {
        let mark = self.cameras.marks[usize::from(client)].take();
        if mark.is_some() {
            self.log("mark taken");
        }
        mark
    }

    /// What Studio does by itself once a run's time is up.
    pub fn end_captures(&mut self) {
        for client in [false, true] {
            let moved = &self.cameras.kept[usize::from(client)]["moved"];
            let up = moved["ends_ms"]
                .as_u64()
                .is_some_and(|ends| ends <= super::now_ms());
            if up {
                let became = self.put_back(client, false);
                self.cameras.kept[usize::from(client)]["came_home"] = json!(became);
            }
        }
    }

    /// The capture template (`luau/capture.luau`), which this follows step by step.
    pub fn capture_step(&mut self, code: &str, data_model: Option<&str>) -> (bool, String) {
        let params = super::long_bracket_param(code).expect("the capture template's PARAMS");
        let step = params["step"].as_str().expect("a step").to_string();
        self.log(&format!("luau capture {step}"));
        let client = data_model == Some("Client");
        if self.capture("play_ends_early") {
            self.playing = false;
        }
        if client && !self.playing {
            // The fake's own words: what Studio says for Client in Edit isn't recorded.
            return (
                true,
                "Client datamodel is not available in Edit mode".into(),
            );
        }
        let place = if self.cameras.other_place {
            "another-place.rbxlx".to_string()
        } else {
            self.place_name()
        };
        let mut out = json!({
            "template": "capture/1",
            "step": step,
            "place_name": place,
            "place_id": if self.options.cloud { 123_456_789 } else { 0 },
            "is_edit": !client,
            "build": "0.751.0.7511598",
        });
        if self.capture("no_camera") {
            out["refused"] = json!("no_camera");
            return (false, out.to_string());
        }
        self.end_captures();
        let camera = self.cameras.view(client).clone();
        let view = usize::from(client);
        let token = params["token"].clone();
        let is_mine = self.cameras.kept[view]["moved"]["token"] == token;
        let is_moved = self.cameras.kept[view]["moved"].is_object();
        if client && params["mark"].is_string() && !self.capture("cover_unknown") {
            let lost = if step == "look" {
                "rise_lost"
            } else {
                "fall_lost"
            };
            out["counted"] = json!(!self.capture("mark_unseen") && !self.capture(lost));
            let half = if step == "look" {
                "menu_closes"
            } else {
                "menu_opens"
            };
            let menu = ["menu", "menu_hidden", half]
                .iter()
                .any(|what| self.capture(what));
            out["covered"] = json!(if menu { 1.0 } else { 0.0 });
        } else if client && params["mark"].is_string() {
            out["counted"] = json!(false);
        }
        match step.as_str() {
            "look" => {
                if is_moved && !is_mine {
                    out["earlier"] = json!(self.put_back(client, false));
                } else {
                    match self.cameras.kept[view]["came_home"].as_str() {
                        Some("put_back") => out["earlier"] = json!("by_itself"),
                        Some("left_there") => out["earlier"] = json!("left_there"),
                        _ => {}
                    }
                }
                let kept = &mut self.cameras.kept[view];
                kept["came_home"] = Value::Null;
                let state = &mut kept["captures"][token.as_str().expect("a token")];
                if params["again"] != true && state.is_null() {
                    *state = json!("open");
                }
                self.take_mark(client);
                if params["mark"].is_string() {
                    if self.capture("no_mark") {
                        out["no_mark"] = json!("The fake Studio's CoreGui can't be used");
                    } else {
                        self.log("mark put");
                        self.cameras.marks[view] = Some(params["mark"].clone());
                    }
                }
                if !self.capture("frames_unknown") {
                    let frames = if self.capture("not_drawing") { 0 } else { 3 };
                    out["frames"] = json!(frames);
                }
                out["camera"] = self.cameras.view(client).clone();
                out["viewport"] = match true {
                    _ if self.capture("other_viewport") => json!([720, 720]),
                    _ if self.capture("small_view") => json!([360, 300]),
                    _ if self.capture("shrinks") && params["again"] == true => json!([360, 300]),
                    _ if self.capture("thin_view") => json!([150, 720]),
                    _ if self.capture("narrow_view") => json!([300, 720]),
                    _ => json!([1280, 720]),
                };
            }
            "aim" => {
                let kept = &self.cameras.kept[view];
                let name = token.as_str().expect("a token");
                let late = params["ends_ms"].as_u64().unwrap() <= super::now_ms();
                if kept["captures"][name].is_null() || self.capture("forgets") {
                    out["refused"] = json!("not_kept");
                    return (false, out.to_string());
                }
                if is_moved || kept["captures"][name] != "open" || late {
                    out["refused"] = json!("too_late");
                    return (false, out.to_string());
                }
                let goal = json!(look_at(&params["position"], &params["look_at"]));
                self.cameras.kept[view]["moved"] = json!({
                    "token": token, "was": camera, "aimed": goal, "ends_ms": params["ends_ms"],
                });
                self.cameras.kept[view]["captures"][name] = json!("moved");
                if self.capture("forgets_the_move") {
                    self.cameras.kept[view] = json!({});
                }
                if !self.capture("ignores_aim") {
                    let mut aimed = camera;
                    aimed["cframe"] = goal;
                    if client {
                        aimed["camera_type"] = json!("Scriptable");
                    }
                    self.set_camera(client, aimed);
                }
                if self.capture("aim_errors") {
                    return (true, "The fake Studio's chunk failed".into());
                }
                out["camera"] = self.cameras.view(client).clone();
            }
            _ => {
                out["camera"] = camera;
                let mark = self.take_mark(client);
                if params["mark"].is_string() {
                    out["marked"] = json!(mark == Some(params["mark"].clone()));
                }
                if is_mine && is_moved {
                    out["is_back"] = json!(self.put_back(client, true) == "put_back");
                } else if let Some(name) = token.as_str() {
                    let state = &mut self.cameras.kept[view]["captures"][name];
                    let is_back = *state == "open" || *state == "closed";
                    *state = json!(if is_back { "closed" } else { "lost" });
                    out["is_back"] = json!(is_back);
                }
                if self.capture("silent_on_back") {
                    out["is_back"] = Value::Null;
                }
            }
        }
        (false, out.to_string())
    }

    /// `screen_capture`: whether it answers with a picture, or with which error.
    pub fn screen_capture(&mut self, args: &Value) -> (bool, String) {
        let id = args["capture_id"].as_str().unwrap_or("");
        let shown = if self.playing { "Client" } else { "Edit" };
        // The fake's own words, for what BetterStudio should never ask.
        if id.is_empty() || args["datamodel_type"] != shown {
            return (true, format!("The fake server shows {shown}"));
        }
        if self.capture("error") {
            return (true, "The fake Studio couldn't take the picture".into());
        }
        self.log(&format!("picture {shown}"));
        (false, String::new())
    }

    /// The content of `screen_capture`'s answer, and then whatever happens as it is taken.
    pub fn pictures(&mut self) -> Vec<Value> {
        let client = self.playing;
        let home = is_at(&self.cameras.view(client)["cframe"], &json!(HOME));
        let shows = |what: &str| self.capture(what);
        let marked = self.cameras.marks[usize::from(client)].is_some() && !shows("mark_unseen");
        let bytes = match home {
            _ if marked && (shows("hidden") || shows("hidden_notice")) => HIDDEN_MARKED,
            _ if marked && shows("menu_hidden") => MENU_MARKED,
            _ if shows("menu") || shows("menu_hidden") => MENU,
            _ if shows("night") => NIGHT,
            _ if shows("hidden") => HIDDEN,
            _ if shows("hidden_notice") => HIDDEN_NOTICE,
            _ if shows("real") => REAL,
            _ if shows("blank") => BLANK,
            _ if shows("truncated") => &SCENE[..SCENE.len() / 2],
            _ if shows("garbage") => b"this is no picture".as_slice(),
            _ if shows("png") => SCENE_PNG,
            true => SCENE,
            false => ELSEWHERE,
        };
        let data = if shows("bad_base64") {
            "%%%".to_string()
        } else {
            base64(bytes)
        };
        let kind = if shows("png") { "png" } else { "jpeg" };
        let picture = json!({
            "type": "image", "data": data, "mimeType": format!("image/{kind}"),
        });
        let count = match () {
            () if shows("none") => 0,
            () if shows("two") => 2,
            () => 1,
        };

        if self.capture("mark_goes") {
            self.take_mark(client);
        }
        if self.capture("person_moves") {
            let mut moved = self.cameras.view(client).clone();
            moved["cframe"][0] = json!(-77.0);
            self.set_camera(client, moved);
        }
        if self.capture("play_begins") {
            self.playing = true;
        }
        if self.capture("play_ends") {
            self.playing = false;
        }
        self.cameras.closed = self.capture("closes");
        self.cameras.other_place = self.capture("other_place");
        vec![picture; count]
    }
}
