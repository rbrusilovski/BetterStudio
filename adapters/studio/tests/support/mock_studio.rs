//! Test-only: a stand-in for Studio itself, for the import templates (roadmap 2E). It runs the
//! real templates in a real Luau, against `mock_studio.luau`, which has the few Studio objects
//! they use. It outlives the fake MCP server that hands it the templates (`relay=<port>` in
//! `fake_studio_mcp.rs`), as Studio does, so what a killed server left behind is still there.
//!
//! It shows that the templates run, wait only where they may, and do what they say. It can't show
//! what real Studio does: that is `tests/LIVE.md`.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use mlua::{FromLuaMulti, Lua, Table, Thread, Value as LuaValue};
use serde_json::{Map, Value, json};

/// What becomes of a template's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// It is given.
    Answer,
    /// Studio does the work, and the answer never comes.
    Silence,
    /// Studio does the work, and the server exits without the answer.
    Exit,
    /// Studio does the work, and the server says that this Studio isn't connected.
    Gone,
    /// The answer never comes, and Studio only does the work when the test says
    /// ([`MockStudio::do_the_rest`]).
    Later,
    /// The answer never comes, and Studio never got it.
    Never,
}

/// One template that ran.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub studio_id: String,
    /// `import_prepare`, `import_add` or `import_read`.
    pub template: String,
    /// A prepare call's step.
    pub step: String,
    /// How often it made Luau wait.
    pub waits: usize,
    /// How many bytes the call was.
    pub bytes: usize,
}

#[derive(Default)]
struct Script {
    ran: Vec<Ran>,
    /// What to do instead of answering, by template and which call of it, from 1.
    then: BTreeMap<(String, usize), Then>,
    /// What a person does during the nth wait, counted over all calls from 1.
    at_wait: BTreeMap<usize, String>,
    /// What a person does just before the nth call of a template or prepare step.
    before: BTreeMap<(String, usize), String>,
    asked: BTreeMap<String, usize>,
    waits: usize,
    waits_of_call: usize,
    later: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct MockStudio {
    lua: Lua,
    script: Arc<Mutex<Script>>,
    port: u16,
}

impl MockStudio {
    /// An open fixture copy with nothing in it.
    pub fn open() -> Self {
        let lua = Lua::new();
        let host = lua.create_table().unwrap();
        let encode = lua.create_function(|_, value: LuaValue| {
            let value = to_json(&value).map_err(mlua::Error::runtime)?;
            Ok(value.to_string())
        });
        let decode = lua.create_function(|lua, text: String| {
            let value: Value = serde_json::from_str(&text).map_err(mlua::Error::external)?;
            from_json(lua, &value)
        });
        let unbase64 = lua
            .create_function(|lua, text: mlua::Buffer| lua.create_buffer(unbase64(&text.to_vec())));
        host.set("encode", encode.unwrap()).unwrap();
        host.set("decode", decode.unwrap()).unwrap();
        host.set("unbase64", unbase64.unwrap()).unwrap();
        let mock = lua
            .load(include_str!("mock_studio.luau"))
            .set_name("mock_studio");
        let (env, person, studio): (Table, Table, Table) = mock.call(host).unwrap();
        lua.set_named_registry_value("env", env).unwrap();
        lua.set_named_registry_value("person", person).unwrap();
        lua.set_named_registry_value("studio", studio).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let studio = Self {
            lua,
            script: Arc::default(),
            port: listener.local_addr().unwrap().port(),
        };
        let serving = studio.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                // A test may kill the server while it asks. Windows then resets the connection, and
                // the call never got here.
                let Ok(mut stream) = stream else { continue };
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(asked) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let answer = serving.asked(
                    asked["studio_id"].as_str().unwrap(),
                    asked["code"].as_str().unwrap(),
                );
                let _ = writeln!(stream, "{answer}");
            }
        });
        studio
    }

    /// The fake server's scenario that hands the templates to this Studio.
    pub fn scenario(&self) -> String {
        format!("normal,relay={}", self.port)
    }

    /// Runs `code` as a person at Studio, and gives what it returns.
    pub fn person<T: FromLuaMulti>(&self, code: &str) -> T {
        let person: Table = self.lua.named_registry_value("person").unwrap();
        let chunk = self
            .lua
            .load(code)
            .set_name("person")
            .set_environment(person);
        chunk.eval().unwrap_or_else(|e| panic!("{code}: {e}"))
    }

    /// The nth call of `template` (from 1) goes like this.
    pub fn then(&self, template: &str, nth: usize, then: Then) {
        self.script().then.insert((template.into(), nth), then);
    }

    /// A person does `code` while Luau waits for the nth time.
    pub fn at_wait(&self, nth: usize, code: &str) {
        self.script().at_wait.insert(nth, code.into());
    }

    /// A person does `code` just before the nth call (from 1) of a template, or of a prepare step.
    pub fn before(&self, what: &str, nth: usize, code: &str) {
        self.script().before.insert((what.into(), nth), code.into());
    }

    /// `does` happens just before the nth call (from 1) of a template, outside Studio. One at a time.
    pub fn before_does(&self, what: &str, nth: usize, does: impl Fn() + Send + 'static) {
        let person: Table = self.lua.named_registry_value("person").unwrap();
        let does = self.lua.create_function(move |_, ()| {
            does();
            Ok(())
        });
        person.set("meanwhile", does.unwrap()).unwrap();
        self.before(what, nth, "meanwhile()");
    }

    /// Studio gets to the calls that went [`Then::Later`], and gives their answers.
    pub fn do_the_rest(&self) -> Vec<Value> {
        let later = std::mem::take(&mut self.script().later);
        later.iter().map(|(id, code)| self.run(id, code)).collect()
    }

    /// Every template that ran, in order.
    pub fn ran(&self) -> Vec<Ran> {
        self.script().ran.clone()
    }

    /// How often a template ran.
    pub fn count(&self, template: &str) -> usize {
        self.ran().iter().filter(|r| r.template == template).count()
    }

    /// How often a template was asked for, whether it ran or not.
    pub fn times_asked(&self, template: &str) -> usize {
        self.script().asked.get(template).copied().unwrap_or(0)
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().unwrap()
    }

    fn asked(&self, studio_id: &str, code: &str) -> Value {
        let (template, _) = what(code);
        let (then, before) = {
            let mut script = self.script();
            let asked = script.asked.entry(template.clone()).or_default();
            *asked += 1;
            let nth = (template.clone(), *asked);
            let then = script.then.get(&nth).copied().unwrap_or(Then::Answer);
            (then, script.before.remove(&nth))
        };
        if let Some(before) = before {
            self.person::<()>(&before);
        }
        let silence = json!({ "then": "silence" });
        match then {
            Then::Answer => {
                let mut answer = self.run(studio_id, code);
                answer["then"] = json!("answer");
                answer
            }
            Then::Silence => {
                self.run(studio_id, code);
                silence
            }
            Then::Exit => {
                self.run(studio_id, code);
                json!({ "then": "exit" })
            }
            Then::Gone => {
                self.run(studio_id, code);
                let text = format!(
                    "The requested `studio_id` is not connected: {studio_id}. Use list_roblox_studios."
                );
                json!({ "then": "answer", "is_error": true, "text": text })
            }
            Then::Later => {
                let kept = (studio_id.to_string(), code.to_string());
                self.script().later.push(kept);
                silence
            }
            Then::Never => silence,
        }
    }

    /// Runs one execute_luau call to its end, in one undo step, as Studio does.
    fn run(&self, studio_id: &str, code: &str) -> Value {
        let (template, step) = what(code);
        if !step.is_empty() {
            let mut script = self.script();
            let asked = script.asked.entry(step.clone()).or_default();
            *asked += 1;
            let nth = (step.clone(), *asked);
            let before = script.before.remove(&nth);
            drop(script);
            if let Some(before) = before {
                self.person::<()>(&before);
            }
        }
        let studio: Table = self.lua.named_registry_value("studio").unwrap();
        let undo: Table = studio.get("undo").unwrap();
        let open = self.lua.create_table().unwrap();
        studio.set("step", &open).unwrap();
        let env: Table = self.lua.named_registry_value("env").unwrap();
        let chunk = self
            .lua
            .load(code)
            .set_name("template")
            .set_environment(env);
        let answer = chunk
            .into_function()
            .and_then(|f| self.lua.create_thread(f))
            .and_then(|thread| self.finish(&thread));
        let waits = std::mem::take(&mut self.script().waits_of_call);
        // A call that changed nothing is no undo step.
        if open.raw_len() > 0 {
            undo.push(open).unwrap();
        }
        studio.set("step", LuaValue::Nil).unwrap();
        self.script().ran.push(Ran {
            studio_id: studio_id.into(),
            template,
            step,
            waits,
            bytes: code.len(),
        });
        match answer {
            Ok(text) => json!({ "is_error": false, "text": text }),
            Err(e) => json!({ "is_error": true, "text": e.to_string() }),
        }
    }

    fn finish(&self, thread: &Thread) -> mlua::Result<String> {
        loop {
            let answer: Option<String> = thread.resume(())?;
            if let Some(answer) = answer {
                return Ok(answer);
            }
            let meanwhile = {
                let mut script = self.script();
                script.waits += 1;
                script.waits_of_call += 1;
                let nth = script.waits;
                script.at_wait.remove(&nth)
            };
            if let Some(meanwhile) = meanwhile {
                self.person::<()>(&meanwhile);
            }
        }
    }
}

/// A template's name and, for a prepare call, its step.
fn what(code: &str) -> (String, String) {
    let first = code.lines().next().unwrap_or_default();
    let name = first.strip_prefix("-- betterstudio:").unwrap_or_default();
    let name = name.split('/').next().unwrap_or_default().to_string();
    let step = code
        .split_once("\"step\":\"")
        .filter(|_| name == "import_prepare");
    let step = step.and_then(|(_, rest)| rest.split('"').next());
    (name, step.unwrap_or_default().to_string())
}

/// As Studio's JSONEncode: a table with a first item is a list, an empty one too, and text must be
/// UTF-8.
fn to_json(value: &LuaValue) -> Result<Value, String> {
    Ok(match value {
        LuaValue::Nil => Value::Null,
        LuaValue::Boolean(b) => json!(b),
        LuaValue::Integer(i) => json!(i),
        LuaValue::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => json!(*n as i64),
        LuaValue::Number(n) if n.is_finite() => json!(n),
        LuaValue::String(s) => json!(&*s.to_str().map_err(|e| e.to_string())?),
        LuaValue::Table(t) if t.metatable().is_none() => {
            let pairs: Vec<(LuaValue, LuaValue)> = t
                .pairs()
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?;
            if t.raw_len() == pairs.len() {
                let items = (1..=pairs.len()).map(|i| to_json(&t.get(i).unwrap()));
                return items.collect::<Result<_, _>>().map(Value::Array);
            }
            let mut out = Map::new();
            for (key, value) in pairs {
                let LuaValue::String(key) = key else {
                    return Err("a table that is neither a list nor an object".into());
                };
                let key = key.to_str().map_err(|e| e.to_string())?.to_string();
                out.insert(key, to_json(&value)?);
            }
            Value::Object(out)
        }
        other => return Err(format!("can't convert a {} to JSON", other.type_name())),
    })
}

/// As Studio's JSONDecode: null is nil.
fn from_json(lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
    Ok(match value {
        Value::Null => LuaValue::Nil,
        Value::Bool(b) => LuaValue::Boolean(*b),
        Value::Number(n) => LuaValue::Number(n.as_f64().unwrap()),
        Value::String(s) => LuaValue::String(lua.create_string(s)?),
        Value::Array(items) => {
            let table = lua.create_table()?;
            for (i, item) in items.iter().enumerate() {
                table.raw_set(i + 1, from_json(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
        Value::Object(fields) => {
            let table = lua.create_table()?;
            for (key, item) in fields {
                table.raw_set(key.as_str(), from_json(lua, item)?)?;
            }
            LuaValue::Table(table)
        }
    })
}

fn unbase64(text: &[u8]) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    assert!(
        !text.is_empty() && text.len().is_multiple_of(4),
        "not whole base64"
    );
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for four in text.chunks(4) {
        let kept = four.iter().take_while(|c| **c != b'=').count();
        let mut n = 0;
        for c in &four[..kept] {
            n = n << 6 | u32::from(value(*c));
        }
        n <<= 6 * (4 - kept);
        out.extend(&n.to_be_bytes()[1..kept]);
    }
    out
}
