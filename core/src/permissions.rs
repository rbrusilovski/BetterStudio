//! The checks that run before any operation's handler (decision 0006 rule 8).

use betterstudio_protocol::channel::{CONTROL_PROJECT, is_control_operation};
use betterstudio_protocol::{
    AccessLevel, ErrorCode, OperationDescriptor, OperationError, Request, ResourceRef,
};
use serde_json::json;

use crate::paths::ScopedPath;
use crate::project::Project;
use crate::session::{ControlConnection, Session};

/// The resource kind whose IDs are project paths. Scope entries of this kind are checked with
/// [`ProjectRoots::resolve`](crate::paths::ProjectRoots::resolve) and compare as folders: an
/// entry covers everything inside it.
pub const FILE_KIND: &str = "file";

/// Decides whether `session` may run `request`, an operation described by `descriptor`. Checks,
/// in order: the request's project and session are the session's (`permission_denied`); a
/// `read_only` session runs only read-only operations (`permission_denied`); `external` and
/// `irreversible` operations need a person's approval, which 1.2 can't collect
/// (`approval_required`); every request scope entry is inside the session's scope
/// (`permission_denied`), and a `file` entry is inside the project (`path_outside_project`).
pub fn check(
    session: &Session,
    request: &Request,
    descriptor: &OperationDescriptor,
) -> Result<(), OperationError> {
    if &request.project != session.project_id() {
        return Err(denied(
            "the request names another project than this session's",
        ));
    }
    if &request.session != session.id() {
        return Err(denied("the request names another session than this one"));
    }
    if !allows(session.access(), descriptor.side_effects.required_access()) {
        return Err(denied(&format!(
            "operation {} changes something, and this session is read-only",
            descriptor.name
        )));
    }
    if descriptor.side_effects.needs_approval() {
        return Err(approval_required(descriptor));
    }
    for entry in &request.scope {
        if !session_scope_covers(session, entry)? {
            return Err(OperationError {
                resource: Some(entry.clone()),
                ..denied("a scope entry is outside this session's scope")
            });
        }
    }
    Ok(())
}

/// Decides whether a control connection may run `request` (decision 0006 rule 8). Checks, in
/// order: the request names `project` `daemon` and the connection's ID as `session`
/// (`permission_denied`); the operation is a `daemon.*` one (`permission_denied`: anything else
/// needs a project session); it needs no approval (`approval_required`); the request names no
/// scope (`permission_denied`: a control connection has no project to scope). No access check:
/// a control connection may run any `daemon.*` operation, `daemon.shutdown` included.
pub fn check_control(
    control: &ControlConnection,
    request: &Request,
    descriptor: &OperationDescriptor,
) -> Result<(), OperationError> {
    if request.project.as_str() != CONTROL_PROJECT {
        return Err(denied(&format!(
            "a request on a control connection names the project {CONTROL_PROJECT:?}"
        )));
    }
    if &request.session != control.id() {
        return Err(denied(
            "the request names another session than this control connection",
        ));
    }
    if !is_control_operation(descriptor.name.as_str()) {
        return Err(denied(&format!(
            "a control connection may run only daemon.* operations; {} needs a project session",
            descriptor.name
        )));
    }
    if descriptor.side_effects.needs_approval() {
        return Err(approval_required(descriptor));
    }
    if !request.scope.is_empty() {
        return Err(denied(
            "a control connection has no project, so its requests can't name a scope",
        ));
    }
    Ok(())
}

fn approval_required(descriptor: &OperationDescriptor) -> OperationError {
    OperationError {
        code: ErrorCode::ApprovalRequired,
        message: format!(
            "operation {} needs a person's approval, and BetterStudio can't ask for it yet",
            descriptor.name
        ),
        resource: None,
        details: None,
        retriable: false,
    }
}

/// Whether `entry` is inside the session's scope. An empty session scope is the whole project,
/// but a `file` entry must still be inside the project.
fn session_scope_covers(session: &Session, entry: &ResourceRef) -> Result<bool, OperationError> {
    let path = if entry.kind.as_str() == FILE_KIND {
        Some(resolve_file_entry(session.project(), entry)?)
    } else {
        None
    };
    if session.scope().is_empty() {
        return Ok(true);
    }
    match path {
        Some(path) => file_scope_covers(session.project(), session.scope(), &path),
        None => Ok(session.scope().contains(entry)),
    }
}

/// Whether one of the `file` entries of `scope` is `path` or a folder holding it. An empty
/// scope covers everything.
pub fn file_scope_covers(
    project: &Project,
    scope: &[ResourceRef],
    path: &ScopedPath,
) -> Result<bool, OperationError> {
    if scope.is_empty() {
        return Ok(true);
    }
    for entry in scope
        .iter()
        .filter(|entry| entry.kind.as_str() == FILE_KIND)
    {
        if path.is_within(&resolve_file_entry(project, entry)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Resolves a `file` scope entry's ID as a project path.
pub fn resolve_file_entry(
    project: &Project,
    entry: &ResourceRef,
) -> Result<ScopedPath, OperationError> {
    project
        .roots()
        .resolve(entry.id.as_str())
        .map_err(|err| OperationError {
            resource: Some(entry.clone()),
            ..err.to_operation_error()
        })
}

/// A `permission_denied` error.
pub fn denied(message: &str) -> OperationError {
    OperationError {
        code: ErrorCode::PermissionDenied,
        message: message.to_string(),
        resource: None,
        details: None,
        retriable: false,
    }
}

/// A `permission_denied` error for a path outside the request's (or session's) scope.
pub(crate) fn path_outside_scope(path: &ScopedPath, input: &str) -> OperationError {
    OperationError {
        details: Some(json!({ "input": input, "relative": path.relative_string() })),
        ..denied("the path is outside this request's scope")
    }
}

/// `true` if `level` may run operations needing `required`.
pub fn allows(level: AccessLevel, required: AccessLevel) -> bool {
    level >= required
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionTable;
    use crate::session::tests::{client, file, project};
    use betterstudio_protocol::{
        DurationClass, OperationName, OperationVersion, ResourceId, ResourceKind, SideEffects,
    };
    use std::sync::Arc;

    fn descriptor(side_effects: SideEffects) -> OperationDescriptor {
        OperationDescriptor {
            name: OperationName::parse("test.op").unwrap(),
            version: OperationVersion::new(1).unwrap(),
            description: "A test operation.".to_string(),
            side_effects,
            required_access: side_effects.required_access(),
            needs_approval: side_effects.needs_approval(),
            duration: DurationClass::Instant,
            cost: "none".to_string(),
            needs_editor: false,
            deadline_seconds: None,
            input_schema: json!(true),
            output_schema: json!(true),
            tool: None,
        }
    }

    fn request(session: &Session, scope: Vec<ResourceRef>) -> Request {
        Request {
            envelope_version: 1,
            project: session.project_id().clone(),
            session: session.id().clone(),
            operation: betterstudio_protocol::Operation {
                name: OperationName::parse("test.op").unwrap(),
                version: OperationVersion::new(1).unwrap(),
            },
            input: json!({}),
            expected_revision: None,
            scope,
            dry_run: false,
            idempotency_key: None,
        }
    }

    fn session(access: AccessLevel, scope: Vec<ResourceRef>) -> (tempfile::TempDir, Arc<Session>) {
        let (dir, project) = project(AccessLevel::ReadWrite);
        let session = SessionTable::new()
            .open(project, access, scope, client())
            .unwrap();
        (dir, session)
    }

    fn code(result: Result<(), OperationError>) -> ErrorCode {
        result.expect_err("expected a refusal").code
    }

    #[test]
    fn another_project_is_permission_denied() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![]);
        let mut request = request(&session, vec![]);
        request.project = betterstudio_protocol::ProjectId::parse("someone-else").unwrap();
        let result = check(&session, &request, &descriptor(SideEffects::ReadOnly));
        assert_eq!(code(result), ErrorCode::PermissionDenied);
    }

    #[test]
    fn another_session_is_permission_denied() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![]);
        let mut request = request(&session, vec![]);
        request.session = betterstudio_protocol::SessionId::parse("other-session").unwrap();
        let result = check(&session, &request, &descriptor(SideEffects::ReadOnly));
        assert_eq!(code(result), ErrorCode::PermissionDenied);
    }

    #[test]
    fn a_read_only_session_running_a_changing_operation_is_permission_denied() {
        let (_dir, session) = session(AccessLevel::ReadOnly, vec![]);
        let request = request(&session, vec![]);
        for side_effects in [SideEffects::ChangesProject, SideEffects::ChangesDaemon] {
            let result = check(&session, &request, &descriptor(side_effects));
            assert_eq!(
                code(result),
                ErrorCode::PermissionDenied,
                "{side_effects:?}"
            );
        }
    }

    #[test]
    fn a_read_only_session_may_run_a_read_only_operation() {
        let (_dir, session) = session(AccessLevel::ReadOnly, vec![]);
        let request = request(&session, vec![]);
        check(&session, &request, &descriptor(SideEffects::ReadOnly)).unwrap();
    }

    #[test]
    fn a_read_write_session_may_run_a_changing_operation() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![]);
        let request = request(&session, vec![]);
        check(&session, &request, &descriptor(SideEffects::ChangesProject)).unwrap();
        check(&session, &request, &descriptor(SideEffects::ChangesDaemon)).unwrap();
    }

    #[test]
    fn external_and_irreversible_operations_need_approval() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![]);
        let request = request(&session, vec![]);
        for side_effects in [SideEffects::External, SideEffects::Irreversible] {
            let result = check(&session, &request, &descriptor(side_effects));
            assert_eq!(
                code(result),
                ErrorCode::ApprovalRequired,
                "{side_effects:?}"
            );
        }
    }

    #[test]
    fn a_scope_entry_outside_the_session_scope_is_permission_denied() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![file("src")]);
        let outside = request(&session, vec![file(".betterstudio")]);
        let result = check(&session, &outside, &descriptor(SideEffects::ReadOnly));
        assert_eq!(code(result), ErrorCode::PermissionDenied);
        let instance = ResourceRef {
            kind: ResourceKind::parse("studio_instance").unwrap(),
            id: ResourceId::parse("Workspace.Part").unwrap(),
        };
        let other_kind = request(&session, vec![instance]);
        let result = check(&session, &other_kind, &descriptor(SideEffects::ReadOnly));
        assert_eq!(code(result), ErrorCode::PermissionDenied);
    }

    #[test]
    fn a_scope_entry_inside_the_session_scope_is_allowed() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![file("src")]);
        let narrower = request(&session, vec![file("src/main.luau"), file("src")]);
        check(
            &session,
            &narrower,
            &descriptor(SideEffects::ChangesProject),
        )
        .unwrap();
    }

    #[test]
    fn any_scope_entry_is_inside_a_whole_project_session() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![]);
        let instance = ResourceRef {
            kind: ResourceKind::parse("studio_instance").unwrap(),
            id: ResourceId::parse("Workspace.Part").unwrap(),
        };
        let request = request(&session, vec![file("src"), instance]);
        check(&session, &request, &descriptor(SideEffects::ReadOnly)).unwrap();
    }

    #[test]
    fn a_file_scope_entry_outside_the_project_is_path_outside_project() {
        let (_dir, session) = session(AccessLevel::ReadWrite, vec![]);
        let request = request(&session, vec![file("../elsewhere")]);
        let result = check(&session, &request, &descriptor(SideEffects::ReadOnly));
        assert_eq!(code(result), ErrorCode::PathOutsideProject);
    }

    #[test]
    fn allows_orders_access_levels() {
        assert!(allows(AccessLevel::ReadWrite, AccessLevel::ReadOnly));
        assert!(!allows(AccessLevel::ReadOnly, AccessLevel::ReadWrite));
    }
}
