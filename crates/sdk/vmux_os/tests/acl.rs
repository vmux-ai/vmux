#![cfg(feature = "acl")]

use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_os::acl::{
    AclAuditEvent, AclDecision, AclEvaluated, AclPlugin, AclSet, CapabilityGrant, CapabilityId,
    CheckFsReadAccess, CheckFsWriteAccess, CheckIpcAccess, CheckNetworkAccess,
    CheckShellOpenAccess, CheckShellRevealAccess, CheckShellTrashAccess, DenialReason, FsScope,
    IpcScope, NetworkScope, OriginPattern, RegisterCapabilityRequest, RevokeCapabilityRequest,
    ShellScope, SubjectContext, WindowPattern,
};

#[derive(Resource, Default)]
struct EvalLog {
    evaluated: Vec<AclEvaluated>,
    audit_messages: Vec<AclAuditEvent>,
    audit_observed: Vec<AclAuditEvent>,
    next_id: u64,
}

fn collect_results(
    mut eval_reader: MessageReader<AclEvaluated>,
    mut audit_reader: MessageReader<AclAuditEvent>,
    mut log: ResMut<EvalLog>,
) {
    for event in eval_reader.read() {
        log.evaluated.push(event.clone());
    }
    for event in audit_reader.read() {
        log.audit_messages.push(event.clone());
    }
}

fn observe_audit(trigger: On<AclAuditEvent>, mut log: ResMut<EvalLog>) {
    log.audit_observed.push(trigger.event().clone());
}

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins(AclPlugin)
        .init_resource::<EvalLog>()
        .add_observer(observe_audit)
        .add_systems(Update, collect_results.after(AclSet::Evaluate));
    app
}

fn subject(window: &str, origin: &str) -> SubjectContext {
    SubjectContext {
        window: window.to_string(),
        origin: origin.to_string(),
    }
}

fn next_correlation_id(app: &mut App) -> u64 {
    let mut log = app.world_mut().resource_mut::<EvalLog>();
    log.next_id += 1;
    log.next_id
}

fn clear_logs(app: &mut App) {
    let mut log = app.world_mut().resource_mut::<EvalLog>();
    log.evaluated.clear();
    log.audit_messages.clear();
    log.audit_observed.clear();
}

fn register_grant(app: &mut App, grant: CapabilityGrant) {
    app.world_mut()
        .write_message(RegisterCapabilityRequest { grant });
    app.update();
}

fn revoke_grant(app: &mut App, id: &str) {
    app.world_mut()
        .write_message(RevokeCapabilityRequest { id: id.into() });
    app.update();
}

fn check_ipc(app: &mut App, subject: SubjectContext, event_id: &str) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckIpcAccess {
        correlation_id,
        subject: subject.clone(),
        event_id: event_id.to_string(),
    });
    app.update();
    take_single_decision(app, correlation_id, &subject, &format!("ipc:{event_id}"))
}

fn check_fs_read(app: &mut App, subject: SubjectContext, path: &str) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckFsReadAccess {
        correlation_id,
        subject: subject.clone(),
        path: PathBuf::from(path),
    });
    app.update();
    take_single_decision(app, correlation_id, &subject, &format!("fs.read:{path}"))
}

fn check_fs_write(app: &mut App, subject: SubjectContext, path: &str) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckFsWriteAccess {
        correlation_id,
        subject: subject.clone(),
        path: PathBuf::from(path),
    });
    app.update();
    take_single_decision(app, correlation_id, &subject, &format!("fs.write:{path}"))
}

fn check_shell_open(app: &mut App, subject: SubjectContext, scheme: &str) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckShellOpenAccess {
        correlation_id,
        subject: subject.clone(),
        scheme: scheme.to_string(),
    });
    app.update();
    take_single_decision(
        app,
        correlation_id,
        &subject,
        &format!("shell.open:{scheme}"),
    )
}

fn check_shell_reveal(app: &mut App, subject: SubjectContext) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckShellRevealAccess {
        correlation_id,
        subject: subject.clone(),
    });
    app.update();
    take_single_decision(app, correlation_id, &subject, "shell.reveal")
}

fn check_shell_trash(app: &mut App, subject: SubjectContext) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckShellTrashAccess {
        correlation_id,
        subject: subject.clone(),
    });
    app.update();
    take_single_decision(app, correlation_id, &subject, "shell.trash")
}

fn check_network(app: &mut App, subject: SubjectContext, origin: &str) -> AclDecision {
    let correlation_id = next_correlation_id(app);
    clear_logs(app);
    app.world_mut().write_message(CheckNetworkAccess {
        correlation_id,
        subject: subject.clone(),
        origin: origin.to_string(),
    });
    app.update();
    take_single_decision(app, correlation_id, &subject, &format!("network:{origin}"))
}

fn take_single_decision(
    app: &App,
    correlation_id: u64,
    expected_subject: &SubjectContext,
    expected_target: &str,
) -> AclDecision {
    let log = app.world().resource::<EvalLog>();
    assert_eq!(log.evaluated.len(), 1);
    let eval = &log.evaluated[0];
    assert_eq!(eval.correlation_id, correlation_id);
    assert_eq!(&eval.subject, expected_subject);
    assert_eq!(eval.target, expected_target);
    let expected_audit = AclAuditEvent {
        subject: expected_subject.clone(),
        resource: expected_target.to_string(),
        decision: eval.decision.clone(),
    };
    assert_eq!(log.audit_messages, vec![expected_audit.clone()]);
    assert_eq!(log.audit_observed, vec![expected_audit]);
    eval.decision.clone()
}

#[test]
fn default_deny_with_no_grants() {
    let mut app = build_app();
    let ctx = subject("main", "vmux://workspace");
    let decisions = vec![
        check_ipc(&mut app, ctx.clone(), "pane.focus"),
        check_fs_read(&mut app, ctx.clone(), "/workspace/readme.md"),
        check_fs_write(&mut app, ctx.clone(), "/workspace/readme.md"),
        check_shell_open(&mut app, ctx.clone(), "https"),
        check_shell_reveal(&mut app, ctx.clone()),
        check_shell_trash(&mut app, ctx.clone()),
        check_network(&mut app, ctx, "https://api.example.com"),
    ];

    for decision in decisions {
        assert_eq!(
            decision,
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant
            }
        );
    }
}

#[test]
fn window_and_origin_pattern_matching_and_localhost_spoof_rejection() {
    let mut app = build_app();
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "exact-win".into(),
            windows: vec![WindowPattern::Exact("main".into())],
            origins: vec![OriginPattern::Exact("https://app.example.com".into())],
            ipc: IpcScope {
                allow_events: vec!["ui.exact".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "prefix-win".into(),
            windows: vec![WindowPattern::Prefix("settings-".into())],
            origins: vec![OriginPattern::Scheme("vmux".into())],
            ipc: IpcScope {
                allow_events: vec!["settings.read".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "local-dev".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Localhost],
            ipc: IpcScope {
                allow_events: vec!["dev.reload".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "empty-windows".into(),
            windows: vec![],
            origins: vec![OriginPattern::Any],
            ipc: IpcScope {
                allow_events: vec!["*".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );

    assert_eq!(
        check_ipc(
            &mut app,
            subject("main", "HTTPS://APP.EXAMPLE.COM/"),
            "ui.exact"
        ),
        AclDecision::Allowed {
            matched_grant: "exact-win".into()
        }
    );
    assert_eq!(
        check_ipc(
            &mut app,
            subject("main-2", "https://app.example.com"),
            "ui.exact"
        ),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_ipc(
            &mut app,
            subject("settings-profile", "vmux://settings"),
            "settings.read"
        ),
        AclDecision::Allowed {
            matched_grant: "prefix-win".into()
        }
    );
    assert_eq!(
        check_ipc(
            &mut app,
            subject("settings-profile", "https://settings"),
            "settings.read"
        ),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    for valid_local in [
        "http://localhost",
        "http://localhost:3000",
        "https://LOCALHOST:8443/",
        "http://127.0.0.1:8080",
        "http://[::1]:5173",
        "ws://[::1]",
    ] {
        assert_eq!(
            check_ipc(&mut app, subject("any-window", valid_local), "dev.reload"),
            AclDecision::Allowed {
                matched_grant: "local-dev".into()
            },
            "expected localhost match for {valid_local}"
        );
    }
    for spoof in [
        "http://localhost.evil.com",
        "http://localhost@evil.com",
        "http://127.0.0.1.evil.com",
        "http://evil.com/localhost",
        "http://[::1]evil.com",
        "localhost:3000",
    ] {
        assert_eq!(
            check_ipc(&mut app, subject("any-window", spoof), "dev.reload"),
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant
            },
            "expected localhost spoof rejection for {spoof}"
        );
    }
}

#[test]
fn ipc_exact_prefix_wildcard_and_cross_grant_deny_overrides_allow() {
    let mut app = build_app();
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "grant-allow-all".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            ipc: IpcScope {
                allow_events: vec!["fs.*".into(), "terminal.open".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "grant-deny-delete".into(),
            windows: vec![WindowPattern::Exact("main".into())],
            origins: vec![OriginPattern::Any],
            ipc: IpcScope {
                allow_events: vec![],
                deny_events: vec!["fs.delete".into(), "fs.admin.*".into()],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "grant-global-star".into(),
            windows: vec![WindowPattern::Exact("admin".into())],
            origins: vec![OriginPattern::Scheme("vmux".into())],
            ipc: IpcScope {
                allow_events: vec!["*".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );

    let main = subject("main", "vmux://app");
    assert_eq!(
        check_ipc(&mut app, main.clone(), "fs.read"),
        AclDecision::Allowed {
            matched_grant: "grant-allow-all".into()
        }
    );
    assert_eq!(
        check_ipc(&mut app, main.clone(), "terminal.open"),
        AclDecision::Allowed {
            matched_grant: "grant-allow-all".into()
        }
    );
    assert_eq!(
        check_ipc(&mut app, main.clone(), "terminal.close"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_ipc(&mut app, main.clone(), "fs.delete"),
        AclDecision::Denied {
            reason: DenialReason::ExplicitlyDenied
        }
    );
    assert_eq!(
        check_ipc(&mut app, main.clone(), "fs.admin.wipe"),
        AclDecision::Denied {
            reason: DenialReason::ExplicitlyDenied
        }
    );
    assert_eq!(
        check_ipc(&mut app, main, ""),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    let admin = subject("admin", "vmux://console");
    assert_eq!(
        check_ipc(&mut app, admin, "anything.goes"),
        AclDecision::Allowed {
            matched_grant: "grant-global-star".into()
        }
    );
}

#[test]
fn fs_scope_root_containment_traversal_rejection_and_cross_grant_deny() {
    let mut app = build_app();
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "workspace-ro".into(),
            windows: vec![WindowPattern::Exact("editor".into())],
            origins: vec![OriginPattern::Any],
            fs: FsScope {
                allow_roots: vec![PathBuf::from("/workspace")],
                deny_roots: vec![],
                read: true,
                write: false,
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "workspace-notes-rw".into(),
            windows: vec![WindowPattern::Exact("editor".into())],
            origins: vec![OriginPattern::Any],
            fs: FsScope {
                allow_roots: vec![PathBuf::from("/workspace/notes")],
                deny_roots: vec![],
                read: true,
                write: true,
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "deny-secrets".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            fs: FsScope {
                allow_roots: vec![],
                deny_roots: vec![PathBuf::from("/workspace/notes/secrets")],
                read: false,
                write: false,
            },
            ..Default::default()
        },
    );

    let editor = subject("editor", "vmux://editor");
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "/workspace/src/main.rs"),
        AclDecision::Allowed {
            matched_grant: "workspace-ro".into()
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "/workspace/./src/main.rs"),
        AclDecision::Allowed {
            matched_grant: "workspace-ro".into()
        }
    );
    assert_eq!(
        check_fs_write(&mut app, editor.clone(), "/workspace/src/main.rs"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_fs_write(&mut app, editor.clone(), "/workspace/notes/todo.md"),
        AclDecision::Allowed {
            matched_grant: "workspace-notes-rw".into()
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "/workspace/notes/secrets/key.pem"),
        AclDecision::Denied {
            reason: DenialReason::ExplicitlyDenied
        }
    );
    assert_eq!(
        check_fs_write(&mut app, editor.clone(), "/workspace/notes/secrets/key.pem"),
        AclDecision::Denied {
            reason: DenialReason::ExplicitlyDenied
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "/workspace_evil/leak.txt"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "/workspace/../etc/passwd"),
        AclDecision::Denied {
            reason: DenialReason::PathTraversalRejected
        }
    );
    assert_eq!(
        check_fs_write(&mut app, editor.clone(), "/workspace/notes/../../etc/hosts"),
        AclDecision::Denied {
            reason: DenialReason::PathTraversalRejected
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "../etc/passwd"),
        AclDecision::Denied {
            reason: DenialReason::PathTraversalRejected
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), "relative/file.txt"),
        AclDecision::Denied {
            reason: DenialReason::InvalidPath
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor.clone(), ""),
        AclDecision::Denied {
            reason: DenialReason::InvalidPath
        }
    );
    assert_eq!(
        check_fs_read(&mut app, editor, "/workspace/bad\0name"),
        AclDecision::Denied {
            reason: DenialReason::InvalidPath
        }
    );
}

#[test]
fn shell_scheme_reveal_and_trash_checks() {
    let mut app = build_app();
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "shell-basic".into(),
            windows: vec![WindowPattern::Exact("main".into())],
            origins: vec![OriginPattern::Scheme("vmux".into())],
            shell: ShellScope {
                allow_open_schemes: vec!["https".into(), "mailto:".into()],
                allow_reveal: true,
                allow_trash: false,
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "shell-trash".into(),
            windows: vec![WindowPattern::Exact("files".into())],
            origins: vec![OriginPattern::Scheme("vmux".into())],
            shell: ShellScope {
                allow_open_schemes: vec![],
                allow_reveal: false,
                allow_trash: true,
            },
            ..Default::default()
        },
    );

    let main = subject("main", "vmux://app");
    assert_eq!(
        check_shell_open(&mut app, main.clone(), "HTTPS"),
        AclDecision::Allowed {
            matched_grant: "shell-basic".into()
        }
    );
    assert_eq!(
        check_shell_open(&mut app, main.clone(), "https://"),
        AclDecision::Allowed {
            matched_grant: "shell-basic".into()
        }
    );
    assert_eq!(
        check_shell_open(&mut app, main.clone(), "mailto"),
        AclDecision::Allowed {
            matched_grant: "shell-basic".into()
        }
    );
    assert_eq!(
        check_shell_open(&mut app, main.clone(), "file"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_shell_open(&mut app, main.clone(), "123invalid"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_shell_reveal(&mut app, main.clone()),
        AclDecision::Allowed {
            matched_grant: "shell-basic".into()
        }
    );
    assert_eq!(
        check_shell_trash(&mut app, main),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );

    let files = subject("files", "vmux://files");
    assert_eq!(
        check_shell_reveal(&mut app, files.clone()),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_shell_trash(&mut app, files),
        AclDecision::Allowed {
            matched_grant: "shell-trash".into()
        }
    );
}

#[test]
fn network_origin_checks_and_cross_grant_deny_overrides_allow() {
    let mut app = build_app();
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "net-https".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            network: NetworkScope {
                allow_origins: vec![
                    OriginPattern::Scheme("https".into()),
                    OriginPattern::Localhost,
                ],
                deny_origins: vec![],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "net-deny-metadata".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            network: NetworkScope {
                allow_origins: vec![],
                deny_origins: vec![OriginPattern::Exact("https://blocked.internal".into())],
            },
            ..Default::default()
        },
    );

    let ctx = subject("browser", "vmux://browser");
    assert_eq!(
        check_network(&mut app, ctx.clone(), "https://api.github.com"),
        AclDecision::Allowed {
            matched_grant: "net-https".into()
        }
    );
    assert_eq!(
        check_network(&mut app, ctx.clone(), "http://127.0.0.1:4000"),
        AclDecision::Allowed {
            matched_grant: "net-https".into()
        }
    );
    assert_eq!(
        check_network(&mut app, ctx.clone(), "http://insecure.example.com"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_network(&mut app, ctx, "https://blocked.internal/"),
        AclDecision::Denied {
            reason: DenialReason::ExplicitlyDenied
        }
    );
}

#[test]
fn live_registration_upsert_and_revocation_and_same_frame_revoke_wins() {
    let mut app = build_app();
    let ctx = subject("main", "vmux://app");

    register_grant(
        &mut app,
        CapabilityGrant {
            id: "dynamic".into(),
            windows: vec![WindowPattern::Exact("main".into())],
            origins: vec![OriginPattern::Any],
            ipc: IpcScope {
                allow_events: vec!["pane.open".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );
    assert_eq!(
        check_ipc(&mut app, ctx.clone(), "pane.open"),
        AclDecision::Allowed {
            matched_grant: "dynamic".into()
        }
    );

    register_grant(
        &mut app,
        CapabilityGrant {
            id: "dynamic".into(),
            windows: vec![WindowPattern::Exact("main".into())],
            origins: vec![OriginPattern::Any],
            ipc: IpcScope {
                allow_events: vec!["pane.close".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );
    let grant_count = app
        .world_mut()
        .query::<&CapabilityGrant>()
        .iter(app.world())
        .count();
    assert_eq!(grant_count, 1);

    assert_eq!(
        check_ipc(&mut app, ctx.clone(), "pane.open"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
    assert_eq!(
        check_ipc(&mut app, ctx.clone(), "pane.close"),
        AclDecision::Allowed {
            matched_grant: "dynamic".into()
        }
    );

    revoke_grant(&mut app, "dynamic");
    assert_eq!(
        check_ipc(&mut app, ctx.clone(), "pane.close"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );

    let same_frame_id = next_correlation_id(&mut app);
    clear_logs(&mut app);
    app.world_mut().write_message(RegisterCapabilityRequest {
        grant: CapabilityGrant {
            id: "ephemeral".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            ipc: IpcScope {
                allow_events: vec!["*".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    });
    app.world_mut().write_message(RevokeCapabilityRequest {
        id: CapabilityId::from("ephemeral"),
    });
    app.world_mut().write_message(CheckIpcAccess {
        correlation_id: same_frame_id,
        subject: ctx.clone(),
        event_id: "pane.close".to_string(),
    });
    app.update();

    assert_eq!(
        take_single_decision(&app, same_frame_id, &ctx, "ipc:pane.close"),
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
}

#[test]
fn audit_event_emitted_automatically_and_manifest_roundtrips_ron_and_json() {
    let mut app = build_app();

    let ron_manifest = r#"
        (
            id: "ron-manifest",
            windows: [Exact("main")],
            origins: [Localhost],
            ipc: (allow_events: ["fs.read"]),
        )
    "#;
    let grant: CapabilityGrant = ron::from_str(ron_manifest).expect("parse RON capability grant");
    let json = serde_json::to_string(&grant).expect("serialize JSON capability grant");
    let roundtrip: CapabilityGrant =
        serde_json::from_str(&json).expect("deserialize JSON capability grant");
    assert_eq!(grant, roundtrip);

    let ctx = subject("main", "http://localhost:3000");
    let correlation_id = next_correlation_id(&mut app);
    clear_logs(&mut app);
    app.world_mut()
        .write_message(RegisterCapabilityRequest { grant: roundtrip });
    app.world_mut().write_message(CheckIpcAccess {
        correlation_id,
        subject: ctx.clone(),
        event_id: "fs.read".to_string(),
    });
    app.update();

    let decision = take_single_decision(&app, correlation_id, &ctx, "ipc:fs.read");
    assert_eq!(
        decision,
        AclDecision::Allowed {
            matched_grant: "ron-manifest".into()
        }
    );
}

#[test]
fn canonical_origin_default_ports_ipv6_and_malformed_rejection() {
    let mut app = build_app();
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "net-allow-web".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            network: NetworkScope {
                allow_origins: vec![
                    OriginPattern::Scheme("https".into()),
                    OriginPattern::Scheme("http".into()),
                ],
                deny_origins: vec![],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "net-deny-internal".into(),
            windows: vec![WindowPattern::Any],
            origins: vec![OriginPattern::Any],
            network: NetworkScope {
                allow_origins: vec![],
                deny_origins: vec![
                    OriginPattern::Exact("https://blocked.internal".into()),
                    OriginPattern::Exact("http://blocked.internal".into()),
                    OriginPattern::Exact("https://[::1]".into()),
                ],
            },
            ..Default::default()
        },
    );
    register_grant(
        &mut app,
        CapabilityGrant {
            id: "subject-internal".into(),
            windows: vec![WindowPattern::Exact("main".into())],
            origins: vec![
                OriginPattern::Exact("https://app.internal".into()),
                OriginPattern::Exact("http://app.internal".into()),
            ],
            ipc: IpcScope {
                allow_events: vec!["app.ping".into()],
                deny_events: vec![],
            },
            ..Default::default()
        },
    );

    let ctx = subject("browser", "vmux://browser");
    for denied in [
        "https://blocked.internal",
        "https://blocked.internal:443",
        "HTTPS://BLOCKED.INTERNAL:443/",
        "http://blocked.internal",
        "http://blocked.internal:80",
        "https://[::1]:443",
        "https://[0:0:0:0:0:0:0:1]:443/",
    ] {
        assert_eq!(
            check_network(&mut app, ctx.clone(), denied),
            AclDecision::Denied {
                reason: DenialReason::ExplicitlyDenied
            },
            "expected explicit deny for {denied}"
        );
    }

    for distinct in [
        "https://blocked.internal:444",
        "http://blocked.internal:81",
        "https://[::1]:444",
    ] {
        assert_eq!(
            check_network(&mut app, ctx.clone(), distinct),
            AclDecision::Allowed {
                matched_grant: "net-allow-web".into()
            },
            "expected distinct non-default port to remain allowed for {distinct}"
        );
    }

    for malformed in [
        "https://blocked.internal:99999",
        "https://blocked.internal:",
        "https://blocked.internal:abc",
        "https://blocked.internal/extra",
        "https://blocked.internal//",
        "https://user@blocked.internal",
        "https://[not-ipv6]:443",
        "blocked.internal",
    ] {
        assert_eq!(
            check_network(&mut app, ctx.clone(), malformed),
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant
            },
            "expected malformed origin rejection for {malformed}"
        );
    }

    for matching_subject in [
        "https://app.internal",
        "https://app.internal:443",
        "HTTPS://APP.INTERNAL:443/",
        "http://app.internal:80",
    ] {
        assert_eq!(
            check_ipc(&mut app, subject("main", matching_subject), "app.ping"),
            AclDecision::Allowed {
                matched_grant: "subject-internal".into()
            },
            "expected subject match for {matching_subject}"
        );
    }
    for non_matching_subject in [
        "https://app.internal:444",
        "http://app.internal:81",
        "https://app.internal/path",
    ] {
        assert_eq!(
            check_ipc(&mut app, subject("main", non_matching_subject), "app.ping"),
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant
            },
            "expected subject mismatch for {non_matching_subject}"
        );
    }
}
