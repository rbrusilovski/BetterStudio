//! The fake Studio's 3D view (roadmap 2A): the camera of the place being edited and of a playtest's
//! player, the capture template's steps on them, and `screen_capture`. The cameras are in the world
//! file, so they outlive the process as Studio's outlive its MCP server.
//!
//! The answers' shape is `screen_capture`'s as the 0.2 spike saw it (one JPEG, no text). A picture
//! shows one scene from where the camera starts and another from anywhere else, so a test can tell
//! which camera it was taken with. Pictures and templates here are made up: no real Studio.
//!
//! Logs `luau capture <step>`, `camera <x>, <y>, <z>` whenever a camera is somewhere else than
//! before, and `picture <Edit or Client>`.
//!
//! `capture=<what>` (repeatable):
//! - The picture: `blank`, `truncated`, `garbage` (no picture at all), `bad_base64`, `png`, `none`,
//!   `two`, `error`.
//! - The view: `not_drawing`, `frames_unknown` (they can't be counted), `no_camera`, `other_view`
//!   (a playtest showing the server's side), `ignores_aim` (the camera stays where it was),
//!   `aim_errors` (the chunk moves the camera and then fails), `stuck` (it can't be put back),
//!   `other_viewport` (a square one).
//! - Something happens as the picture is taken: `person_moves` (the camera), `play_begins`,
//!   `closes` (the place), `other_place` (another place is open).

use serde_json::{Value, json};

use super::Fake;

const SCENE: &[u8] = include_bytes!("../fixtures/pictures/scene.jpg");
const SCENE_PNG: &[u8] = include_bytes!("../fixtures/pictures/scene.png");
const ELSEWHERE: &[u8] = include_bytes!("../fixtures/pictures/elsewhere.jpg");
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
        }
        cameras
    }

    pub fn save(&self) -> Value {
        json!({ "edit": self.edit, "client": self.client })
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

    /// The capture template (`luau/capture.luau`), which this follows step by step.
    pub fn capture_step(&mut self, code: &str, data_model: Option<&str>) -> (bool, String) {
        let params = super::long_bracket_param(code).expect("the capture template's PARAMS");
        let step = params["step"].as_str().expect("a step").to_string();
        self.log(&format!("luau capture {step}"));
        let client = data_model == Some("Client");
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
        let camera = self.cameras.view(client).clone();
        match step.as_str() {
            "aim" => {
                let goal = look_at(&params["position"], &params["look_at"]);
                if !self.capture("ignores_aim") {
                    let mut aimed = camera.clone();
                    aimed["cframe"] = json!(goal);
                    if client {
                        aimed["camera_type"] = json!("Scriptable");
                    }
                    self.set_camera(client, aimed);
                }
                if self.capture("aim_errors") {
                    return (true, "The fake Studio's chunk failed".into());
                }
                out["was"] = camera;
                out["camera"] = self.cameras.view(client).clone();
            }
            "look" => {
                if !self.capture("frames_unknown") {
                    let frames = if self.capture("not_drawing") { 0 } else { 3 };
                    out["frames"] = json!(frames);
                }
                out["camera"] = camera;
                let square = self.capture("other_viewport");
                out["viewport"] = json!([if square { 720 } else { 1280 }, 720]);
            }
            _ => {
                let (was, only) = (&params["was"], &params["only_if_at"]);
                if was.is_object() && (only.is_null() || is_at(&camera["cframe"], only)) {
                    if !self.capture("stuck") {
                        self.set_camera(client, was.clone());
                    }
                    let now = &self.cameras.view(client)["cframe"];
                    out["is_back"] = json!(is_at(now, &was["cframe"]));
                }
                out["camera"] = camera;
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
        let bytes = match home {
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

        if self.capture("person_moves") {
            let mut moved = self.cameras.view(client).clone();
            moved["cframe"][0] = json!(-77.0);
            self.set_camera(client, moved);
        }
        if self.capture("play_begins") {
            self.playing = true;
        }
        self.cameras.closed = self.capture("closes");
        self.cameras.other_place = self.capture("other_place");
        vec![picture; count]
    }
}
