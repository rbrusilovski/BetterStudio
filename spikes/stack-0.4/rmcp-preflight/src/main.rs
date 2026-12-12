//! Throwaway check for BetterStudio roadmap 0.4 (stack decision). Not production code.
//!
//! Decision 0001 asks whether the official Rust MCP SDK (rmcp) can reproduce the 0.2 spike's
//! preflight.mjs: start Roblox Studio's built-in MCP server, initialize, list its tools and
//! list open Studios. This runs that on Windows. It is read-only: the only calls are
//! tools/list and list_roblox_studios (no execute_luau, so no undo waypoints in Studio).
//!
//! Usage: rmcp-preflight <launch> [out.json]
//!   cmd   `cmd.exe /c %LOCALAPPDATA%\Roblox\mcp.bat`, Roblox's documented Windows launch
//!   bat   spawn mcp.bat directly (Rust's std runs .bat files through cmd.exe itself)
//!   exe   StudioMCP.exe, found the way mcp.bat's own fallback finds it (registry ContentFolder)
//!   path  any OS: $STUDIO_MCP_PATH, else /Applications/RobloxStudio.app/Contents/MacOS/StudioMCP

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use rmcp::ServiceExt;
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Diagnostic markers on stderr, so a crash shows which step it happened in.
macro_rules! stage {
    ($($arg:tt)*) => { eprintln!("[stage] {}", format!($($arg)*)) };
}

#[tokio::main]
async fn main() {
    stage!("main start");
    let args: Vec<String> = std::env::args().collect();
    let launch = args.get(1).cloned().unwrap_or_else(|| "cmd".into());
    let out = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| format!("preflight-rust-{launch}.json"));

    let mut ev = json!({
        "script": "rmcp-preflight",
        "question": "Can rmcp's client reproduce 0.2's preflight.mjs on Windows? (decision 0001, consequences for 0.4, item 1)",
        "sdk": "rmcp 3.13.0 (features: client, transport-child-process)",
        "launch": launch,
        "startedAtUnixMs": unix_ms(),
    });
    let code = match run(&launch, &mut ev).await {
        Ok(()) => 0,
        Err(e) => {
            ev["error"] = json!(e.to_string());
            1
        }
    };
    ev["finishedAtUnixMs"] = json!(unix_ms());
    ev["exitCode"] = json!(code);
    std::fs::write(&out, serde_json::to_string_pretty(&ev).expect("json") + "\n")
        .expect("write evidence");
    println!("{}", summarize(&ev));
    println!("exit {code}, saved {out}");
    std::process::exit(code);
}

async fn run(launch: &str, ev: &mut Value) -> Result<(), BoxError> {
    let mcp_bat = || -> Result<String, BoxError> {
        Ok(format!(r"{}\Roblox\mcp.bat", std::env::var("LOCALAPPDATA")?))
    };
    let cmd = match launch {
        "cmd" => {
            let mut c = Command::new("cmd.exe");
            c.arg("/c").arg(mcp_bat()?);
            c
        }
        "bat" => Command::new(mcp_bat()?),
        "exe" => Command::new(studio_mcp_from_registry()?),
        // Any OS: STUDIO_MCP_PATH (same variable as the 0.2 spike), else the macOS location.
        "path" => Command::new(std::env::var("STUDIO_MCP_PATH").unwrap_or_else(|_| {
            "/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP".into()
        })),
        other => {
            return Err(format!("unknown launch mode '{other}' (use cmd, bat, exe or path)").into())
        }
    };
    ev["command"] = json!(format!("{:?}", cmd.as_std()));
    ev["processCheck"] = json!(if cfg!(windows) {
        "StudioMCP.exe processes listed with PowerShell before, during and after the run"
    } else {
        "not available on this OS (Windows only)"
    });

    let before = studio_mcp_procs();
    ev["studioMcpBefore"] = procs_json(&before);

    // Spawn the server and run the MCP initialize handshake.
    let t0 = Instant::now();
    let (transport, stderr) = TokioChildProcess::builder(cmd)
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(mut s) = stderr {
            let _ = s.read_to_string(&mut buf).await;
        }
        buf
    });
    let client = tokio::time::timeout(CALL_TIMEOUT, ().serve(transport))
        .await
        .map_err(|_| "timeout: initialize")??;
    ev["connectMs"] = json!(ms(t0));
    ev["serverInfo"] = serde_json::to_value(client.peer_info())?;

    let during = studio_mcp_procs();
    let started: Vec<(u32, u32)> = during
        .iter()
        .copied()
        .filter(|(pid, _)| !before.iter().any(|(b, _)| b == pid))
        .collect();
    ev["studioMcpStartedByThisRun"] = procs_json(&started);

    // tools/list (all pages).
    let t1 = Instant::now();
    let tools = tokio::time::timeout(CALL_TIMEOUT, client.list_all_tools())
        .await
        .map_err(|_| "timeout: tools/list")??;
    let mut names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
    names.sort();
    ev["toolsListMs"] = json!(ms(t1));
    ev["toolCount"] = json!(names.len());
    ev["toolNames"] = json!(names);

    // list_roblox_studios: the one tool call 0.2's preflight made.
    let t2 = Instant::now();
    let res = tokio::time::timeout(
        CALL_TIMEOUT,
        client.call_tool(CallToolRequestParams::new("list_roblox_studios")),
    )
    .await
    .map_err(|_| "timeout: list_roblox_studios")??;
    let res_json = serde_json::to_value(&res)?;
    let text: String = res_json["content"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    ev["listStudios"] = json!({
        "ms": ms(t2),
        "isError": res_json.get("isError").cloned().unwrap_or(Value::Null),
        "text": text,
        "parsed": serde_json::from_str::<Value>(&text).ok(),
    });

    // Shut down, then check the server process is really gone. On Windows, killing a
    // launcher (cmd.exe) does not kill what it started, so this matters for supervision.
    let t3 = Instant::now();
    let quit = client.cancel().await;
    ev["shutdown"] = json!({ "ms": ms(t3), "quitReason": format!("{quit:?}") });
    tokio::time::sleep(Duration::from_secs(2)).await;
    let after = studio_mcp_procs();
    let leftover: Vec<u32> = started
        .iter()
        .map(|(pid, _)| *pid)
        .filter(|pid| after.iter().any(|(a, _)| a == pid))
        .collect();
    ev["studioMcpLeftAfterShutdown"] = json!(leftover);
    ev["stderr"] = json!(tokio::time::timeout(Duration::from_secs(2), stderr_task)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default());

    // Never leave stray servers behind: kill only processes this run started.
    for pid in &leftover {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
    }
    Ok(())
}

/// Same lookup as mcp.bat's fallback: HKCU\Software\Roblox\RobloxStudio ContentFolder, then
/// StudioMCP.exe in the folder above it.
fn studio_mcp_from_registry() -> Result<PathBuf, BoxError> {
    let out = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Roblox\RobloxStudio", "/v", "ContentFolder"])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let value = text
        .lines()
        .find(|l| l.contains("ContentFolder"))
        .and_then(|l| l.split("REG_SZ").nth(1))
        .map(str::trim)
        .ok_or("ContentFolder not found in the registry")?;
    let exe = PathBuf::from(value)
        .parent()
        .ok_or("ContentFolder has no parent folder")?
        .join("StudioMCP.exe");
    if !exe.exists() {
        return Err(format!("not found: {}", exe.display()).into());
    }
    Ok(exe)
}

/// Running StudioMCP.exe processes as (pid, parent pid).
fn studio_mcp_procs() -> Vec<(u32, u32)> {
    let script = "Get-CimInstance Win32_Process -Filter \"Name='StudioMCP.exe'\" | ForEach-Object { \"$($_.ProcessId),$($_.ParentProcessId)\" }";
    let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (a, b) = l.trim().split_once(',')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect()
}

fn procs_json(p: &[(u32, u32)]) -> Value {
    json!(p
        .iter()
        .map(|(pid, ppid)| json!({ "pid": pid, "parentPid": ppid }))
        .collect::<Vec<_>>())
}

fn summarize(ev: &Value) -> String {
    let studios = ev["listStudios"]["parsed"]["studios"]
        .as_array()
        .map(|s| {
            s.iter()
                .map(|x| format!("{} ({})", x["name"], x["mode"]))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_else(|| "?".into());
    format!(
        "launch={} connect={}ms tools={} studios=[{}] leftover={} error={}",
        ev["launch"].as_str().unwrap_or("?"),
        ev["connectMs"],
        ev["toolCount"],
        studios,
        ev["studioMcpLeftAfterShutdown"],
        ev.get("error").map(|e| e.to_string()).unwrap_or_else(|| "none".into())
    )
}

fn ms(t: Instant) -> f64 {
    (t.elapsed().as_secs_f64() * 10_000.0).round() / 10.0
}

fn unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
