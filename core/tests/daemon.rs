//! The real `betterstudio-daemon` binary, driven through `betterstudio_sdk::client` (roadmap
//! 1.2, decision 0006 rules 2–5 and 8).
//!
//! - `lifecycle_*`: starting, refusing a second daemon, replacing a stale socket, stopping (from a
//!   control connection, or from a `read_write` session only while it is the only one open).
//! - `e2e_*`: two clients on one daemon at once, each with its own session.
//!
//! Every daemon a test starts is killed when its [`Daemon`] guard drops, even if the test fails,
//! and every wait has a deadline, so a broken daemon fails a test instead of hanging CI.
//! Every result is read with `OperationResult::from_json`, which runs `validate()`.

mod support;

use std::process::Command;
use std::time::{Duration, Instant};

use betterstudio_core::project::{InitOptions, Project};
use betterstudio_protocol::channel::{ClientName, Hello};
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::{Client, ClientError};
use serde_json::{Value, json};
use support::*;

// ---------------------------------------------------------------------------------------------
// Lifecycle (decision 0006 rule 5)
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_start_then_connect_works() {
    let address = TestAddress::new();
    let daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let result = call(&mut client, "daemon.status", json!({})).await;
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let output = result.output.unwrap();
    assert_eq!(output["envelope_version"], json!(1));
    assert_eq!(output["sessions"], json!(1));

    // The log names the address without a full home path.
    let log = daemon.wait_for_log("listening on").await;
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"))
        && home.len() > 1
    {
        assert!(!log.contains(&home), "the log holds the home path: {log}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_second_start_exits_already_running() {
    let address = TestAddress::new();
    let mut first = Daemon::start(&address).await;
    let started = Instant::now();
    let mut second = Daemon::spawn(&address);
    let status = second.exited().await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(
        status.code(),
        Some(EXIT_ALREADY_RUNNING),
        "{}",
        second.stderr()
    );
    assert!(second.stderr().contains("already running"));
    assert!(first.is_running(), "the first daemon keeps running");
    let project = project_dir(AccessLevel::ReadWrite);
    assert!(
        connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_ok()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_a_control_connection_exits_0_with_sessions_open() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let _reader = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut control = connect_control(&address).await.unwrap();
    let request = control.request("daemon.shutdown", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.output.unwrap()["stopping"], json!(true));

    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    #[cfg(unix)]
    assert!(
        !address.socket_path().exists(),
        "the socket file is removed"
    );
    assert!(matches!(
        writer.connection().read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
    assert!(
        connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_err(),
        "nothing answers any more"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_the_only_read_write_session_exits_0() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let result = call(&mut client, "daemon.shutdown", json!({})).await;
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.output.unwrap()["stopping"], json!(true));

    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    #[cfg(unix)]
    assert!(
        !address.socket_path().exists(),
        "the socket file is removed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_read_write_with_another_session_open_is_denied() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let other_project = project_dir(AccessLevel::ReadWrite);
    let mut other = connect(&address, &other_project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let result = call(&mut writer, "daemon.shutdown", json!({})).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
    assert!(
        result.errors[0].message.contains("other session"),
        "{result:?}"
    );

    // Still running: the second session still works, and so does the first.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(daemon.is_running());
    let info = call(&mut other, "project.info", json!({})).await;
    assert_eq!(info.status, Status::Succeeded, "{info:?}");
    let status = call(&mut writer, "daemon.status", json!({})).await;
    assert_eq!(status.output.unwrap()["sessions"], json!(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_control_connection_may_run_only_daemon_operations() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let mut control = connect_control(&address).await.unwrap();
    let request = control.request("project.info", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
    let request = control.request("daemon.status", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(
        result.output.unwrap()["sessions"],
        json!(0),
        "a control connection isn't a session"
    );
    assert!(daemon.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_read_only_is_denied() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let result = call(&mut client, "daemon.shutdown", json!({})).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);

    // Still running and still answering, on the same connection and a new one.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(daemon.is_running());
    let status = call(&mut client, "daemon.status", json!({})).await;
    assert_eq!(status.status, Status::Succeeded);
    assert!(
        connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_ok()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_bad_arguments_exit_1_and_help_exits_0() {
    let binary = env!("CARGO_BIN_EXE_betterstudio-daemon");
    let help = Command::new(binary).arg("--help").output().unwrap();
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("betterstudio-daemon run"));
    for args in [&[][..], &["start"], &["run", "extra"]] {
        let out = Command::new(binary).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_concurrent_starts_leave_exactly_one_daemon() {
    for round in 0..3 {
        let address = TestAddress::new();
        let mut daemons: Vec<Daemon> = (0..6).map(|_| Daemon::spawn(&address)).collect();
        let deadline = Instant::now() + TIMEOUT;
        let mut exits = Vec::new();
        loop {
            exits.clear();
            for daemon in &mut daemons {
                if let Some(status) = daemon.child.try_wait().unwrap() {
                    exits.push(status.code());
                }
            }
            if exits.len() >= daemons.len() - 1 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "round {round}: only {} of the extra daemons exited",
                exits.len()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            exits,
            vec![Some(EXIT_ALREADY_RUNNING); daemons.len() - 1],
            "round {round}"
        );
        // The one left answers, and keeps running.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let running = daemons
            .iter_mut()
            .map(Daemon::is_running)
            .filter(|r| *r)
            .count();
        assert_eq!(running, 1, "round {round}");
        let project = project_dir(AccessLevel::ReadOnly);
        let deadline = Instant::now() + TIMEOUT;
        while connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_err()
        {
            assert!(
                Instant::now() < deadline,
                "round {round}: the winner answers"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_stale_socket_is_replaced() {
    let address = TestAddress::new();
    let mut crashed = Daemon::start(&address).await;
    // SIGKILL: the daemon gets no chance to remove its socket file.
    crashed.child.kill().unwrap();
    crashed.child.wait().unwrap();
    assert!(address.socket_path().exists(), "a crash leaves the file");

    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    assert_eq!(
        call(&mut client, "project.info", json!({})).await.status,
        Status::Succeeded
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_sigterm_stops_cleanly() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();

    // std can't send SIGTERM without unsafe code; the `kill` command can.
    let sent = Command::new("kill")
        .args(["-TERM", &daemon.child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    assert!(daemon.stderr().contains("SIGTERM"), "{}", daemon.stderr());
    assert!(
        !address.socket_path().exists(),
        "the socket file is removed"
    );
    assert!(matches!(
        client.connection().read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_unsafe_socket_folder_exits_1() {
    use std::os::unix::fs::PermissionsExt;
    let address = TestAddress::new();
    let folder = address.socket_path().parent().unwrap();
    std::fs::create_dir(folder).unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut daemon = Daemon::spawn(&address);
    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(1), "{}", daemon.stderr());
    assert!(daemon.stderr().contains("mode 755"), "{}", daemon.stderr());
}

// ---------------------------------------------------------------------------------------------
// End to end: two clients, one daemon (the Phase 1 gate's first half, without Studio)
// ---------------------------------------------------------------------------------------------

/// `project.info`'s output without the fields that are the asking session's own.
fn project_view(result: &OperationResult) -> Value {
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let mut output = result.output.clone().unwrap();
    output.as_object_mut().unwrap().remove("session");
    output
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_two_clients_get_their_own_sessions_on_one_project() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let a = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    assert_ne!(a.session(), b.session(), "each gets its own session");
    assert_eq!(a.project(), b.project(), "both see the same project");
    let status = call(&mut b, "daemon.status", json!({})).await;
    assert_eq!(status.output.unwrap()["sessions"], json!(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_both_clients_read_the_same_project_info() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut a = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    // Both at once.
    let request_a = a.request("project.info", 1, json!({}));
    let request_b = b.request("project.info", 1, json!({}));
    let (ra, rb) = tokio::join!(a.call(&request_a), b.call(&request_b));
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    assert_eq!(project_view(&ra), project_view(&rb));
    assert_eq!(ra.output.as_ref().unwrap()["session"], json!(a.session()));
    assert_eq!(rb.output.as_ref().unwrap()["session"], json!(b.session()));
    assert_eq!(project_view(&ra)["project"], json!(a.project()));
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_read_only_is_refused_a_changing_operation_that_read_write_may_run() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut reader = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut writer = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    assert_eq!(reader.welcome().access, AccessLevel::ReadOnly);
    assert_eq!(writer.welcome().access, AccessLevel::ReadWrite);

    // daemon.shutdown is the one changing operation in 1.2; as a dry run it stops nothing.
    let mut request = reader.request("daemon.shutdown", 1, json!({}));
    request.dry_run = true;
    let refused = reader.call(&request).await.unwrap();
    assert_eq!(first_error(&refused), ErrorCode::PermissionDenied);
    assert!(
        refused.errors[0].message.contains("read-only"),
        "{refused:?}"
    );

    // The writer may run it only while it is the only session open.
    let mut request = writer.request("daemon.shutdown", 1, json!({}));
    request.dry_run = true;
    let not_alone = writer.call(&request).await.unwrap();
    assert_eq!(first_error(&not_alone), ErrorCode::PermissionDenied);
    assert!(
        not_alone.errors[0].message.contains("other session"),
        "{not_alone:?}"
    );

    drop(reader);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let allowed = writer.call(&request).await.unwrap();
        if allowed.status == Status::Succeeded {
            assert!(allowed.dry_run);
            assert_eq!(allowed.output.unwrap()["stopping"], json!(false));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the reader's session ends: {allowed:?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(daemon.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_closing_one_client_leaves_the_other_working() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let a = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    drop(a);

    // The daemon ends a's session; b carries on.
    let mut sessions = Value::Null;
    let deadline = Instant::now() + TIMEOUT;
    while sessions != json!(1) {
        assert!(Instant::now() < deadline, "a's session ends: {sessions}");
        let status = call(&mut b, "daemon.status", json!({})).await;
        sessions = status.output.unwrap()["sessions"].clone();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let info = call(&mut b, "project.info", json!({})).await;
    assert_eq!(info.status, Status::Succeeded);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_a_request_with_the_other_clients_session_is_denied() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let a = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let mut request = b.request("project.info", 1, json!({}));
    request.session = a.session().clone();
    let result = b.call(&request).await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);

    // A project the connection didn't open is denied too.
    let other = project_dir(AccessLevel::ReadWrite);
    let c = connect(&address, &other, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut request = b.request("project.info", 1, json!({}));
    request.project = c.project().clone();
    let result = b.call(&request).await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_project_max_access_caps_the_session() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadOnly);
    let mut client = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    assert_eq!(client.welcome().access, AccessLevel::ReadOnly);
    let result = call(&mut client, "daemon.shutdown", json!({})).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_a_copied_project_folder_is_refused_while_the_original_is_open() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let original = project_dir(AccessLevel::ReadWrite);
    let copy = tempfile::tempdir().unwrap();
    std::fs::create_dir(copy.path().join(".betterstudio")).unwrap();
    std::fs::copy(
        original.path().join(".betterstudio").join("project.json"),
        copy.path().join(".betterstudio").join("project.json"),
    )
    .unwrap();
    let _open = connect(&address, &original, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let err = connect(&address, &copy, AccessLevel::ReadOnly)
        .await
        .unwrap_err();
    let ClientError::Refused(err) = err else {
        panic!("expected a refusal, got {err}");
    };
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert!(err.message.contains("copy"), "{err:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_the_welcome_lists_roots_outside_the_project_folder() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;

    // No extra roots: nothing to show.
    let plain = project_dir(AccessLevel::ReadWrite);
    let client = connect(&address, &plain, AccessLevel::ReadOnly)
        .await
        .unwrap();
    assert!(client.welcome().roots_outside_project.is_empty());

    // One root inside the folder, one beside it: only the one beside it is listed.
    let outer = tempfile::tempdir().unwrap();
    let game = outer.path().join("game");
    std::fs::create_dir_all(game.join("art")).unwrap();
    std::fs::create_dir(outer.path().join("shared")).unwrap();
    let options = InitOptions {
        roots: vec!["art".to_string(), "../shared".to_string()],
        max_access: AccessLevel::ReadWrite,
    };
    Project::init(&game, options).unwrap();
    let client = Client::connect(
        &address.address,
        &Hello::new(
            ClientName {
                name: "daemon-test".into(),
                version: "0.0.0".into(),
            },
            game.to_str().unwrap(),
            AccessLevel::ReadOnly,
        ),
        TIMEOUT,
    )
    .await
    .unwrap();
    let outside = &client.welcome().roots_outside_project;
    assert_eq!(outside.len(), 1, "{outside:?}");
    let shared = std::fs::canonicalize(outer.path().join("shared")).unwrap();
    let shared_name = shared.file_name().unwrap().to_str().unwrap();
    assert!(
        outside[0].ends_with(shared_name) && !outside[0].starts_with(r"\\?\"),
        "{outside:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// daemon.operations (decision 0008 rule 11)
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn e2e_daemon_operations_lists_every_builtin_from_a_session_and_a_control_connection() {
    use betterstudio_core::registry::Registry;
    use betterstudio_protocol::OperationList;

    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut session = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut control = connect_control(&address).await.unwrap();

    let from_session = call(&mut session, "daemon.operations", json!({})).await;
    let request = control.request("daemon.operations", 1, json!({}));
    let from_control = control.call(&request).await.unwrap();

    // What the daemon adds to the registry's own operations: a new tool goes in here.
    let added = ["mesh.inspect", "rig.inspect", "studio.capture"];
    let expected = Registry::builtin().list();
    for result in [&from_session, &from_control] {
        assert_eq!(result.status, Status::Succeeded, "{result:?}");
        let list: OperationList = serde_json::from_value(result.output.clone().unwrap()).unwrap();
        let names: Vec<&str> = list.operations.iter().map(|d| d.name.as_str()).collect();
        let names: Vec<&str> = names.into_iter().filter(|n| !added.contains(n)).collect();
        assert_eq!(
            names,
            [
                "asset.check",
                "asset.import",
                "asset.import_by_hand",
                "daemon.operations",
                "daemon.shutdown",
                "daemon.status",
                "evidence.inspect",
                "evidence.list",
                "knowledge.check",
                "knowledge.lookup",
                "knowledge.read",
                "knowledge.search",
                "project.info",
                "skills.inspect",
                "skills.install",
                "skills.list",
                "skills.read",
                "skills.remove",
                "skills.report",
                "skills.rollback",
                "skills.run",
                "skills.run_change",
                "skills.update",
                "skills.use",
                "studio.probe",
                "studio.read",
                "studio.run_tests",
                "studio.set_properties",
                "sync.check",
                "sync.read_script",
                "sync.status",
                "sync.write_script",
            ]
        );
        for descriptor in &list.operations {
            assert!(
                descriptor
                    .input_schema
                    .as_object()
                    .is_some_and(|s| !s.is_empty()),
                "{}",
                descriptor.name
            );
            assert!(
                descriptor
                    .output_schema
                    .as_object()
                    .is_some_and(|s| !s.is_empty()),
                "{}",
                descriptor.name
            );
        }
        // Each schema is the registry's own for that operation, unchanged (0006 rule 9). What the
        // daemon adds is checked where it is tested.
        let (tools, builtin): (Vec<_>, Vec<_>) =
            (list.operations.into_iter()).partition(|d| added.contains(&d.name.as_str()));
        assert_eq!(builtin, expected);
        let tools: Vec<&str> = tools.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(tools, added);
    }

    drop(session);
    let request = control.request("daemon.shutdown", 1, json!({}));
    let stopped = control.call(&request).await.unwrap();
    assert_eq!(stopped.status, Status::Succeeded, "{stopped:?}");
    assert_eq!(daemon.exited().await.code(), Some(0), "{}", daemon.stderr());
}

/// Roadmap 1.9 (decision 0013 rule 8): a person can see which agents are connected, and with what
/// access. The names are the clients' own words, so they are cleaned before anyone is shown them,
/// and no session's agent is given the others'.
#[tokio::test(flavor = "multi_thread")]
async fn e2e_status_names_every_connected_client_to_a_person_only() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let open = async |name: &str, version: &str, access| {
        let client = ClientName {
            name: name.into(),
            version: version.into(),
        };
        let hello = Hello::new(client, project.path().to_str().unwrap(), access);
        Client::connect(&address.address, &hello, TIMEOUT)
            .await
            .unwrap()
    };
    let _claude = open("claude-code", "2.1.334", AccessLevel::ReadOnly).await;
    let odd = format!("\u{1b}[31mred\u{202e}\n{}", "x".repeat(300));
    let _odd = open(&odd, "\u{7}", AccessLevel::ReadOnly).await;
    let mut codex = open("codex-mcp-client", "0.98.0", AccessLevel::ReadWrite).await;
    let status = call(&mut codex, "daemon.status", json!({})).await;
    let output = status.output.unwrap();
    assert_eq!(output["sessions"], 3);
    assert!(output.get("clients").is_none(), "{output}");
    let mut control = connect_control(&address).await.unwrap();
    let request = control.request("daemon.status", 1, json!({}));
    let output = control.call(&request).await.unwrap().output.unwrap();
    assert_eq!(output["sessions"], 3, "a control connection is no session");
    let clients = output["clients"].as_array().unwrap();
    assert_eq!(clients.len(), 3);
    // Sorted by name. The escape character, the text-direction mark and the line break are gone,
    // and the name is cut to 64 characters.
    let shown = clients[0]["name"].as_str().unwrap();
    assert!(shown.starts_with("[31mredxxx"), "{shown:?}");
    assert_eq!(shown.chars().count(), 64);
    assert_eq!(clients[0]["version"], "");
    assert_eq!(
        clients[1],
        json!({ "name": "claude-code", "version": "2.1.334", "access": "read_only" })
    );
    assert_eq!(
        clients[2],
        json!({ "name": "codex-mcp-client", "version": "0.98.0", "access": "read_write" })
    );
}
