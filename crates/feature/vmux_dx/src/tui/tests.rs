use vmux_job::JobWake;

use super::*;
use crate::policy::GIB;

#[test]
fn duplicate_storage_check_and_preflight_deduplicate_per_operation() {
    let mut app = App::new();
    app.insert_resource(JobWake(
        std::sync::Arc::new(vmux_ecs::cli::CliWake::current()).into(),
    ))
    .add_plugins(TuiPlugin)
    .insert_resource(TerminalMode {
        interactive: false,
        color: false,
        width: 80,
        theme: ThemePreset::CatppuccinMocha,
    });
    let root = app
        .world_mut()
        .spawn((
            CliInvocation {
                command: "dx.build".into(),
                arguments: Default::default(),
            },
            HudSession::from_invocation(
                &CliInvocation {
                    command: "dx.build".into(),
                    arguments: Default::default(),
                },
                false,
            ),
        ))
        .id();
    app.world_mut()
        .spawn((crate::steps::StoragePreflightStep, ChildOf(root)));
    app.world_mut().write_message(StorageReported {
        root,
        free_bytes: 400 * GIB,
        cache_bytes: None,
        warning: None,
        phase: StoragePhase::Check,
        profile: None,
    });
    app.update();
    let session = app.world().get::<HudSession>(root).unwrap();
    assert!(session.pending_check_storage.is_some());
    assert!(!session.preflight_storage_reported);
    app.world_mut().write_message(StorageReported {
        root,
        free_bytes: 399 * GIB,
        cache_bytes: None,
        warning: None,
        phase: StoragePhase::Preflight,
        profile: None,
    });
    app.update();
    let session = app.world().get::<HudSession>(root).unwrap();
    assert!(session.pending_check_storage.is_none());
    assert!(session.preflight_storage_reported);
    assert_eq!(session.free_bytes, Some(399 * GIB));
}

#[cfg(not(feature = "runtime-cli"))]
#[test]
fn non_interactive_tui_command_fails_fast_without_spawning_a_cockpit() {
    let mut app = App::new();
    app.insert_resource(JobWake(
        std::sync::Arc::new(vmux_ecs::cli::CliWake::current()).into(),
    ))
    .add_plugins(TuiPlugin)
    .insert_resource(TerminalMode {
        interactive: false,
        color: false,
        width: 80,
        theme: ThemePreset::CatppuccinMocha,
    });
    let root = app
        .world_mut()
        .spawn(CliInvocation {
            command: "dx.tui".into(),
            arguments: Default::default(),
        })
        .id();
    app.update();
    let result = app.world().get::<CliResult>(root).unwrap();
    assert!(
        result
            .0
            .as_ref()
            .unwrap_err()
            .contains("Interactive TUI requires a terminal")
    );
}
