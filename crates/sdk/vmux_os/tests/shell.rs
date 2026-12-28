#![cfg(feature = "shell")]

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::JobsPlugin;
use vmux_os::shell::{
    AllowedUrlSchemes, DeepLinkError, DeepLinkIngress, DeepLinkReceived, DeepLinkRejected,
    DeepLinkSchemes, OpenExternalUrlRequest, RevealPathRequest, ShellBackend, ShellDryRunEntry,
    ShellDryRunLog, ShellError, ShellOperationCompleted, ShellOperationId, ShellOperationKind,
    ShellOutcome, ShellPlugin, TrashPathRequest,
};

fn dry_run_app() -> App {
    let mut app = App::new();
    app.add_plugins((JobsPlugin, ShellPlugin))
        .insert_resource(ShellBackend::DryRun);
    app
}

fn dry_run_log(app: &mut App) -> ShellDryRunLog {
    let world = app.world_mut();
    world
        .query::<&ShellDryRunLog>()
        .single(world)
        .expect("shell dry-run log entity")
        .clone()
}

fn drain_completions(app: &mut App, expected: usize) -> Vec<ShellOperationCompleted> {
    let mut collected = Vec::new();
    for _ in 0..200 {
        app.update();
        let mut messages = app
            .world_mut()
            .resource_mut::<Messages<ShellOperationCompleted>>();
        collected.extend(messages.drain());
        if collected.len() >= expected {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    collected
}

#[test]
fn open_external_url_enforces_scheme_allowlist_and_sanitizes_input() {
    let mut app = dry_run_app();
    let cases = [
        (1, "https://example.com/docs?q=1&tab=api", true),
        (2, "http://example.com", true),
        (3, "mailto:support@vmux.ai", true),
        (4, "HTTPS://Vmux.ai/path", true),
        (5, "javascript:alert(1)", false),
        (6, "file:///etc/passwd", false),
        (7, "data:text/html,<script>alert(1)</script>", false),
        (8, "ftp://example.com/file", false),
        (9, "", false),
        (10, "   ", false),
        (11, "https://example.com\n", false),
        (12, "https://example.com\0evil", false),
        (13, "not-a-valid-url", false),
        (14, "https://", false),
    ];

    {
        let mut writer = app
            .world_mut()
            .resource_mut::<Messages<OpenExternalUrlRequest>>();
        for (id, url, _) in cases {
            writer.write(OpenExternalUrlRequest {
                id: ShellOperationId(id),
                url: url.to_string(),
            });
        }
    }

    let completions = drain_completions(&mut app, cases.len());
    assert_eq!(completions.len(), cases.len());

    for (id, url, should_accept) in cases {
        let event = completions
            .iter()
            .find(|event| event.id == ShellOperationId(id))
            .unwrap_or_else(|| panic!("missing completion for {id} ({url})"));
        if should_accept {
            assert_eq!(event.outcome, ShellOutcome::Ok, "expected ok for {url}");
        } else {
            assert!(
                matches!(event.outcome, ShellOutcome::Rejected(_)),
                "expected rejection for {url}, got {:?}",
                event.outcome
            );
        }
    }

    let log = dry_run_log(&mut app);
    assert_eq!(log.entries.len(), 4);
    assert_eq!(
        log.entries[0],
        ShellDryRunEntry {
            id: ShellOperationId(1),
            kind: ShellOperationKind::OpenExternalUrl,
            target: "https://example.com/docs?q=1&tab=api".to_string(),
        }
    );
    assert_eq!(log.entries[2].target, "mailto:support@vmux.ai");
}

#[test]
fn open_external_url_respects_custom_allowed_schemes() {
    let mut app = dry_run_app();
    let existing: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, With<AllowedUrlSchemes>>()
        .iter(app.world())
        .collect();
    for entity in existing {
        app.world_mut().despawn(entity);
    }
    app.world_mut().spawn(AllowedUrlSchemes {
        schemes: vec!["https".to_string()],
    });
    app.world_mut().spawn(AllowedUrlSchemes {
        schemes: vec!["ssh".to_string()],
    });

    {
        let mut writer = app
            .world_mut()
            .resource_mut::<Messages<OpenExternalUrlRequest>>();
        writer.write(OpenExternalUrlRequest {
            id: ShellOperationId(10),
            url: "http://example.com".to_string(),
        });
        writer.write(OpenExternalUrlRequest {
            id: ShellOperationId(11),
            url: "ssh://git@github.com/vmux-ai/vmux".to_string(),
        });
    }

    let completions = drain_completions(&mut app, 2);
    let http_outcome = &completions
        .iter()
        .find(|event| event.id == ShellOperationId(10))
        .expect("http completion")
        .outcome;
    assert_eq!(
        *http_outcome,
        ShellOutcome::Rejected(ShellError::DisallowedUrlScheme {
            scheme: "http".to_string(),
        })
    );

    let ssh_outcome = &completions
        .iter()
        .find(|event| event.id == ShellOperationId(11))
        .expect("ssh completion")
        .outcome;
    assert_eq!(*ssh_outcome, ShellOutcome::Ok);
}

#[test]
fn reveal_path_spawns_operation_entity_and_completes() {
    let mut app = dry_run_app();
    let target = PathBuf::from("/tmp/vmux-reveal-demo.txt");

    {
        let mut writer = app
            .world_mut()
            .resource_mut::<Messages<RevealPathRequest>>();
        writer.write(RevealPathRequest {
            id: ShellOperationId(21),
            path: target.clone(),
        });
        writer.write(RevealPathRequest {
            id: ShellOperationId(22),
            path: PathBuf::new(),
        });
        writer.write(RevealPathRequest {
            id: ShellOperationId(23),
            path: PathBuf::from("/tmp/bad\0path"),
        });
    }

    let completions = drain_completions(&mut app, 3);
    assert_eq!(completions.len(), 3);

    let ok_event = completions
        .iter()
        .find(|event| event.id == ShellOperationId(21))
        .expect("reveal ok");
    assert_eq!(ok_event.outcome, ShellOutcome::Ok);

    assert_eq!(
        completions
            .iter()
            .find(|event| event.id == ShellOperationId(22))
            .expect("reveal empty rejected")
            .outcome,
        ShellOutcome::Rejected(ShellError::EmptyPath)
    );
    assert_eq!(
        completions
            .iter()
            .find(|event| event.id == ShellOperationId(23))
            .expect("reveal nul rejected")
            .outcome,
        ShellOutcome::Rejected(ShellError::PathContainsNul)
    );

    let mut ops = app
        .world_mut()
        .query_filtered::<(&ShellOperationId, &OperationState), With<Operation>>();
    let states: Vec<_> = ops
        .iter(app.world())
        .map(|(id, state)| (*id, state.clone()))
        .collect();
    assert_eq!(
        states,
        vec![(ShellOperationId(21), OperationState::Succeeded)]
    );

    let log = dry_run_log(&mut app);
    assert_eq!(
        log.entries,
        vec![ShellDryRunEntry {
            id: ShellOperationId(21),
            kind: ShellOperationKind::RevealPath,
            target: target.to_string_lossy().into_owned(),
        }]
    );
}

#[test]
fn trash_path_completes_success_and_propagates_job_failure() {
    let mut app = dry_run_app();
    let dir = tempfile::tempdir().expect("tempdir");
    let first = dir.path().join("first.txt");
    let second = dir.path().join("second.txt");

    {
        let mut writer = app.world_mut().resource_mut::<Messages<TrashPathRequest>>();
        writer.write(TrashPathRequest {
            id: ShellOperationId(31),
            path: first.clone(),
        });
        writer.write(TrashPathRequest {
            id: ShellOperationId(32),
            path: PathBuf::new(),
        });
    }

    let first_batch = drain_completions(&mut app, 2);
    assert_eq!(
        first_batch
            .iter()
            .find(|event| event.id == ShellOperationId(31))
            .expect("trash ok")
            .outcome,
        ShellOutcome::Ok
    );
    assert_eq!(
        first_batch
            .iter()
            .find(|event| event.id == ShellOperationId(32))
            .expect("trash empty rejected")
            .outcome,
        ShellOutcome::Rejected(ShellError::EmptyPath)
    );

    let world = app.world_mut();
    world
        .query::<&mut ShellDryRunLog>()
        .single_mut(world)
        .expect("shell dry-run log entity")
        .fail_next = Some(ShellError::Backend("permission denied".to_string()));
    app.world_mut()
        .resource_mut::<Messages<TrashPathRequest>>()
        .write(TrashPathRequest {
            id: ShellOperationId(33),
            path: second.clone(),
        });

    let failed_batch = drain_completions(&mut app, 1);
    assert_eq!(
        failed_batch,
        vec![ShellOperationCompleted {
            id: ShellOperationId(33),
            outcome: ShellOutcome::Failed(ShellError::Backend("permission denied".to_string())),
        }]
    );

    let mut ops = app
        .world_mut()
        .query_filtered::<(&ShellOperationId, &OperationState), With<Operation>>();
    let failed_state = ops
        .iter(app.world())
        .find(|(id, _)| **id == ShellOperationId(33))
        .map(|(_, state)| state.clone());
    assert_eq!(failed_state, Some(OperationState::Failed));
}

#[test]
fn deep_link_dispatch_filters_registered_schemes_and_rejects_malformed_uris() {
    let mut app = dry_run_app();
    app.world_mut().spawn(DeepLinkSchemes {
        schemes: vec!["my-app".to_string()],
    });

    {
        let mut ingress = app.world_mut().resource_mut::<Messages<DeepLinkIngress>>();
        ingress.write(DeepLinkIngress {
            uri: "vmux://open?url=https%3A%2F%2Fvmux.ai".to_string(),
        });
        ingress.write(DeepLinkIngress {
            uri: "MY-APP://workspace/42".to_string(),
        });
        ingress.write(DeepLinkIngress {
            uri: "evil://steal".to_string(),
        });
        ingress.write(DeepLinkIngress {
            uri: "vmux://bad\nnewline".to_string(),
        });
        ingress.write(DeepLinkIngress { uri: String::new() });
    }

    app.update();

    let received: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<DeepLinkReceived>>()
        .drain()
        .collect();
    assert_eq!(
        received,
        vec![
            DeepLinkReceived {
                uri: "vmux://open?url=https%3A%2F%2Fvmux.ai".to_string(),
            },
            DeepLinkReceived {
                uri: "MY-APP://workspace/42".to_string(),
            },
        ]
    );

    let rejected: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<DeepLinkRejected>>()
        .drain()
        .collect();
    assert_eq!(rejected.len(), 3);
    assert_eq!(
        rejected[0],
        DeepLinkRejected {
            uri: "evil://steal".to_string(),
            reason: DeepLinkError::UnregisteredScheme {
                scheme: "evil".to_string(),
            },
        }
    );
    assert_eq!(
        rejected[1],
        DeepLinkRejected {
            uri: "vmux://bad\nnewline".to_string(),
            reason: DeepLinkError::ContainsControlChars,
        }
    );
    assert_eq!(
        rejected[2],
        DeepLinkRejected {
            uri: String::new(),
            reason: DeepLinkError::EmptyUri,
        }
    );
}
