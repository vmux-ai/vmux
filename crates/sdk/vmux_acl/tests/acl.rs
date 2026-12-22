use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_acl::{
    Acl, AclAuditEvent, AclDecision, AclPlugin, AclSet, CapabilityGrant, CapabilityId,
    DenialReason, FsScope, IpcScope, NetworkScope, OriginPattern, RegisterCapabilityRequest,
    RevokeCapabilityRequest, ShellScope, SubjectContext, WindowPattern,
};

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins(AclPlugin);
    app
}

fn subject(window: &str, origin: &str) -> SubjectContext {
    SubjectContext {
        window: window.to_string(),
        origin: origin.to_string(),
    }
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

#[test]
fn default_deny_with_no_grants() {
    let mut app = build_app();
    let ctx = subject("main", "vmux://workspace");
    let decisions = app
        .world_mut()
        .run_system_once(move |acl: Acl| {
            vec![
                acl.check_ipc(&ctx, "pane.focus"),
                acl.check_fs_read(&ctx, Path::new("/workspace/readme.md")),
                acl.check_fs_write(&ctx, Path::new("/workspace/readme.md")),
                acl.check_shell_open(&ctx, "https"),
                acl.check_shell_reveal(&ctx),
                acl.check_shell_trash(&ctx),
                acl.check_network(&ctx, "https://api.example.com"),
            ]
        })
        .unwrap();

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

    app.world_mut()
        .run_system_once(|acl: Acl| {
            assert_eq!(
                acl.check_ipc(&subject("main", "HTTPS://APP.EXAMPLE.COM/"), "ui.exact"),
                AclDecision::Allowed {
                    matched_grant: "exact-win".into()
                }
            );
            assert_eq!(
                acl.check_ipc(&subject("main-2", "https://app.example.com"), "ui.exact"),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_ipc(
                    &subject("settings-profile", "vmux://settings"),
                    "settings.read"
                ),
                AclDecision::Allowed {
                    matched_grant: "prefix-win".into()
                }
            );
            assert_eq!(
                acl.check_ipc(
                    &subject("settings-profile", "https://settings"),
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
                    acl.check_ipc(&subject("any-window", valid_local), "dev.reload"),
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
                    acl.check_ipc(&subject("any-window", spoof), "dev.reload"),
                    AclDecision::Denied {
                        reason: DenialReason::NoMatchingGrant
                    },
                    "expected localhost spoof rejection for {spoof}"
                );
            }
        })
        .unwrap();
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

    app.world_mut()
        .run_system_once(|acl: Acl| {
            let main = subject("main", "vmux://app");
            assert_eq!(
                acl.check_ipc(&main, "fs.read"),
                AclDecision::Allowed {
                    matched_grant: "grant-allow-all".into()
                }
            );
            assert_eq!(
                acl.check_ipc(&main, "terminal.open"),
                AclDecision::Allowed {
                    matched_grant: "grant-allow-all".into()
                }
            );
            assert_eq!(
                acl.check_ipc(&main, "terminal.close"),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_ipc(&main, "fs.delete"),
                AclDecision::Denied {
                    reason: DenialReason::ExplicitlyDenied
                }
            );
            assert_eq!(
                acl.check_ipc(&main, "fs.admin.wipe"),
                AclDecision::Denied {
                    reason: DenialReason::ExplicitlyDenied
                }
            );
            assert_eq!(
                acl.check_ipc(&main, ""),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            let admin = subject("admin", "vmux://console");
            assert_eq!(
                acl.check_ipc(&admin, "anything.goes"),
                AclDecision::Allowed {
                    matched_grant: "grant-global-star".into()
                }
            );
        })
        .unwrap();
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

    app.world_mut()
        .run_system_once(|acl: Acl| {
            let editor = subject("editor", "vmux://editor");
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("/workspace/src/main.rs")),
                AclDecision::Allowed {
                    matched_grant: "workspace-ro".into()
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("/workspace/./src/main.rs")),
                AclDecision::Allowed {
                    matched_grant: "workspace-ro".into()
                }
            );
            assert_eq!(
                acl.check_fs_write(&editor, Path::new("/workspace/src/main.rs")),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_fs_write(&editor, Path::new("/workspace/notes/todo.md")),
                AclDecision::Allowed {
                    matched_grant: "workspace-notes-rw".into()
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("/workspace/notes/secrets/key.pem")),
                AclDecision::Denied {
                    reason: DenialReason::ExplicitlyDenied
                }
            );
            assert_eq!(
                acl.check_fs_write(&editor, Path::new("/workspace/notes/secrets/key.pem")),
                AclDecision::Denied {
                    reason: DenialReason::ExplicitlyDenied
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("/workspace_evil/leak.txt")),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("/workspace/../etc/passwd")),
                AclDecision::Denied {
                    reason: DenialReason::PathTraversalRejected
                }
            );
            assert_eq!(
                acl.check_fs_write(&editor, Path::new("/workspace/notes/../../etc/hosts")),
                AclDecision::Denied {
                    reason: DenialReason::PathTraversalRejected
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("../etc/passwd")),
                AclDecision::Denied {
                    reason: DenialReason::PathTraversalRejected
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("relative/file.txt")),
                AclDecision::Denied {
                    reason: DenialReason::InvalidPath
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("")),
                AclDecision::Denied {
                    reason: DenialReason::InvalidPath
                }
            );
            assert_eq!(
                acl.check_fs_read(&editor, Path::new("/workspace/bad\0name")),
                AclDecision::Denied {
                    reason: DenialReason::InvalidPath
                }
            );
        })
        .unwrap();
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

    app.world_mut()
        .run_system_once(|acl: Acl| {
            let main = subject("main", "vmux://app");
            assert_eq!(
                acl.check_shell_open(&main, "HTTPS"),
                AclDecision::Allowed {
                    matched_grant: "shell-basic".into()
                }
            );
            assert_eq!(
                acl.check_shell_open(&main, "https://"),
                AclDecision::Allowed {
                    matched_grant: "shell-basic".into()
                }
            );
            assert_eq!(
                acl.check_shell_open(&main, "mailto"),
                AclDecision::Allowed {
                    matched_grant: "shell-basic".into()
                }
            );
            assert_eq!(
                acl.check_shell_open(&main, "file"),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_shell_open(&main, "123invalid"),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_shell_reveal(&main),
                AclDecision::Allowed {
                    matched_grant: "shell-basic".into()
                }
            );
            assert_eq!(
                acl.check_shell_trash(&main),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );

            let files = subject("files", "vmux://files");
            assert_eq!(
                acl.check_shell_reveal(&files),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_shell_trash(&files),
                AclDecision::Allowed {
                    matched_grant: "shell-trash".into()
                }
            );
        })
        .unwrap();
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

    app.world_mut()
        .run_system_once(|acl: Acl| {
            let ctx = subject("browser", "vmux://browser");
            assert_eq!(
                acl.check_network(&ctx, "https://api.github.com"),
                AclDecision::Allowed {
                    matched_grant: "net-https".into()
                }
            );
            assert_eq!(
                acl.check_network(&ctx, "http://127.0.0.1:4000"),
                AclDecision::Allowed {
                    matched_grant: "net-https".into()
                }
            );
            assert_eq!(
                acl.check_network(&ctx, "http://insecure.example.com"),
                AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant
                }
            );
            assert_eq!(
                acl.check_network(&ctx, "https://blocked.internal/"),
                AclDecision::Denied {
                    reason: DenialReason::ExplicitlyDenied
                }
            );
        })
        .unwrap();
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
    let first = app
        .world_mut()
        .run_system_once({
            let ctx = ctx.clone();
            move |acl: Acl| acl.check_ipc(&ctx, "pane.open")
        })
        .unwrap();
    assert_eq!(
        first,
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

    let after_upsert = app
        .world_mut()
        .run_system_once({
            let ctx = ctx.clone();
            move |acl: Acl| {
                (
                    acl.check_ipc(&ctx, "pane.open"),
                    acl.check_ipc(&ctx, "pane.close"),
                )
            }
        })
        .unwrap();
    assert_eq!(
        after_upsert,
        (
            AclDecision::Denied {
                reason: DenialReason::NoMatchingGrant
            },
            AclDecision::Allowed {
                matched_grant: "dynamic".into()
            }
        )
    );

    revoke_grant(&mut app, "dynamic");
    let after_revoke = app
        .world_mut()
        .run_system_once({
            let ctx = ctx.clone();
            move |acl: Acl| acl.check_ipc(&ctx, "pane.close")
        })
        .unwrap();
    assert_eq!(
        after_revoke,
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );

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
    app.update();

    let after_same_frame = app
        .world_mut()
        .run_system_once(move |acl: Acl| acl.check_ipc(&ctx, "pane.close"))
        .unwrap();
    assert_eq!(
        after_same_frame,
        AclDecision::Denied {
            reason: DenialReason::NoMatchingGrant
        }
    );
}

#[test]
fn audit_event_works_as_message_and_observer_event_and_manifest_roundtrips_ron_and_json() {
    #[derive(Resource, Default)]
    struct AuditLog {
        from_messages: Vec<AclAuditEvent>,
        from_observer: Vec<AclAuditEvent>,
    }

    fn collect_messages(mut reader: MessageReader<AclAuditEvent>, mut log: ResMut<AuditLog>) {
        for event in reader.read() {
            log.from_messages.push(event.clone());
        }
    }

    fn observe_event(trigger: On<AclAuditEvent>, mut log: ResMut<AuditLog>) {
        log.from_observer.push(trigger.event().clone());
    }

    let mut app = build_app();
    app.init_resource::<AuditLog>()
        .add_observer(observe_event)
        .add_systems(Update, collect_messages.after(AclSet::Revoke));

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

    register_grant(&mut app, roundtrip);

    let ctx = subject("main", "http://localhost:3000");
    let decision = app
        .world_mut()
        .run_system_once({
            let ctx = ctx.clone();
            move |acl: Acl| acl.check_ipc(&ctx, "fs.read")
        })
        .unwrap();
    let audit = AclAuditEvent {
        subject: ctx,
        resource: "ipc:fs.read".into(),
        decision,
    };
    app.world_mut().write_message(audit.clone());
    app.world_mut().trigger(audit.clone());
    app.update();

    let log = app.world().resource::<AuditLog>();
    assert_eq!(log.from_messages, vec![audit.clone()]);
    assert_eq!(log.from_observer, vec![audit]);
}
