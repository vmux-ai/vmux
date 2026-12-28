#![cfg(feature = "dialog")]

use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::thread;

use bevy_app::App;
use bevy_ecs::message::Messages;
use vmux_window::dialog::{
    AlertDialogCompleted, AlertDialogOutcome, AlertDialogRequest, AlertKind, CancelDialogRequest,
    DialogBackend, DialogError, DialogId, DialogKind, DialogOperation, DialogPhase, DialogPlugin,
    DialogTestBackend, FileDialogCompleted, FileDialogOutcome, FileFilter, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins(DialogPlugin)
        .insert_resource(DialogBackend::Test);
    app
}

fn drain_file_completions(app: &mut App) -> Vec<FileDialogCompleted> {
    app.world_mut()
        .resource_mut::<Messages<FileDialogCompleted>>()
        .drain()
        .collect()
}

fn drain_alert_completions(app: &mut App) -> Vec<AlertDialogCompleted> {
    app.world_mut()
        .resource_mut::<Messages<AlertDialogCompleted>>()
        .drain()
        .collect()
}

fn active_operations(app: &mut App) -> Vec<(DialogId, DialogOperation)> {
    let mut query = app.world_mut().query::<(&DialogId, &DialogOperation)>();
    query.iter(app.world()).map(|(id, op)| (*id, *op)).collect()
}

#[test]
fn open_file_dialog_normalizes_filters_completes_and_retires_entity() {
    let mut app = test_app();
    let expected_paths = vec![PathBuf::from("/tmp/a.rs"), PathBuf::from("/tmp/b.rs")];
    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .open_responses
        .push_back(FileDialogOutcome {
            paths: expected_paths.clone(),
            cancelled: false,
            error: None,
        });

    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(1),
        title: Some("  Select Sources  ".to_string()),
        directory: Some(PathBuf::from("/tmp")),
        filters: vec![FileFilter {
            name: " Rust ".to_string(),
            extensions: vec![".rs".to_string(), " toml ".to_string()],
        }],
        multiple: true,
        pick_directories: false,
    });

    app.update();

    let completed = drain_file_completions(&mut app);
    assert_eq!(
        completed,
        vec![FileDialogCompleted {
            id: DialogId(1),
            paths: expected_paths,
            cancelled: false,
            error: None,
        }]
    );
    assert!(active_operations(&mut app).is_empty());

    let backend = app.world().resource::<DialogTestBackend>();
    assert_eq!(backend.recorded_open.len(), 1);
    assert_eq!(
        backend.recorded_open[0].title.as_deref(),
        Some("Select Sources")
    );
    assert_eq!(
        backend.recorded_open[0].filters,
        vec![FileFilter {
            name: "Rust".to_string(),
            extensions: vec!["rs".to_string(), "toml".to_string()],
        }]
    );
}

#[test]
fn save_file_dialog_completes_and_retires_entity() {
    let mut app = test_app();
    let target = PathBuf::from("/tmp/export.json");
    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .save_responses
        .push_back(FileDialogOutcome {
            paths: vec![target.clone()],
            cancelled: false,
            error: None,
        });

    app.world_mut().write_message(SaveFileDialogRequest {
        id: DialogId(2),
        title: Some("Export".to_string()),
        directory: Some(PathBuf::from("/tmp")),
        default_name: Some(" export.json ".to_string()),
        filters: vec![FileFilter {
            name: "JSON".to_string(),
            extensions: vec!["json".to_string()],
        }],
    });

    app.update();

    let completed = drain_file_completions(&mut app);
    assert_eq!(
        completed,
        vec![FileDialogCompleted {
            id: DialogId(2),
            paths: vec![target],
            cancelled: false,
            error: None,
        }]
    );
    assert!(active_operations(&mut app).is_empty());

    let backend = app.world().resource::<DialogTestBackend>();
    assert_eq!(backend.recorded_save.len(), 1);
    assert_eq!(
        backend.recorded_save[0].default_name.as_deref(),
        Some("export.json")
    );
}

#[test]
fn alert_dialog_returns_selected_button_and_retires_entity() {
    let mut app = test_app();
    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .alert_responses
        .push_back(AlertDialogOutcome {
            button_index: Some(1),
            cancelled: false,
            error: None,
        });

    app.world_mut().write_message(AlertDialogRequest {
        id: DialogId(3),
        title: "Delete workspace?".to_string(),
        message: "This removes local state.".to_string(),
        kind: AlertKind::Warning,
        buttons: vec!["Cancel".to_string(), "Delete".to_string()],
    });

    app.update();

    let completed = drain_alert_completions(&mut app);
    assert_eq!(
        completed,
        vec![AlertDialogCompleted {
            id: DialogId(3),
            button_index: Some(1),
            cancelled: false,
            error: None,
        }]
    );
    assert!(active_operations(&mut app).is_empty());
    assert_eq!(
        app.world()
            .resource::<DialogTestBackend>()
            .recorded_alerts
            .len(),
        1
    );
}

#[test]
fn validation_rejects_invalid_filters_options_and_alert_payloads() {
    let mut app = test_app();

    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(10),
        filters: vec![FileFilter {
            name: "   ".to_string(),
            extensions: vec!["rs".to_string()],
        }],
        ..Default::default()
    });
    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(11),
        filters: vec![FileFilter {
            name: "Empty".to_string(),
            extensions: Vec::new(),
        }],
        ..Default::default()
    });
    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(12),
        filters: vec![FileFilter {
            name: "BadExt".to_string(),
            extensions: vec!["*.rs".to_string()],
        }],
        ..Default::default()
    });
    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(13),
        pick_directories: true,
        filters: vec![FileFilter {
            name: "Text".to_string(),
            extensions: vec!["txt".to_string()],
        }],
        ..Default::default()
    });
    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(14),
        directory: Some(PathBuf::new()),
        ..Default::default()
    });
    app.world_mut().write_message(SaveFileDialogRequest {
        id: DialogId(15),
        default_name: Some("nested/file.txt".to_string()),
        ..Default::default()
    });
    app.world_mut().write_message(AlertDialogRequest {
        id: DialogId(16),
        title: "   ".to_string(),
        message: String::new(),
        kind: AlertKind::Error,
        buttons: vec!["OK".to_string()],
    });
    app.world_mut().write_message(AlertDialogRequest {
        id: DialogId(17),
        title: "Notice".to_string(),
        message: "Body".to_string(),
        kind: AlertKind::Info,
        buttons: vec!["OK".to_string(), "  ".to_string()],
    });

    app.update();

    let file_errors = drain_file_completions(&mut app);
    assert_eq!(file_errors.len(), 6);
    assert_eq!(file_errors[0].error, Some(DialogError::EmptyFilterName));
    assert_eq!(
        file_errors[1].error,
        Some(DialogError::EmptyFilterExtensions {
            filter: "Empty".to_string(),
        })
    );
    assert_eq!(
        file_errors[2].error,
        Some(DialogError::InvalidFilterExtension {
            extension: "*.rs".to_string(),
        })
    );
    assert_eq!(
        file_errors[3].error,
        Some(DialogError::FiltersNotAllowedForDirectories)
    );
    assert_eq!(file_errors[4].error, Some(DialogError::EmptyDirectory));
    assert_eq!(file_errors[5].error, Some(DialogError::InvalidDefaultName));
    for entry in &file_errors {
        assert!(!entry.cancelled);
        assert!(entry.paths.is_empty());
    }

    let alert_errors = drain_alert_completions(&mut app);
    assert_eq!(alert_errors.len(), 2);
    assert_eq!(alert_errors[0].error, Some(DialogError::EmptyAlertContent));
    assert_eq!(
        alert_errors[1].error,
        Some(DialogError::EmptyAlertButtonLabel)
    );
    for entry in &alert_errors {
        assert!(!entry.cancelled);
        assert!(entry.button_index.is_none());
    }

    let backend = app.world().resource::<DialogTestBackend>();
    assert!(backend.recorded_open.is_empty());
    assert!(backend.recorded_save.is_empty());
    assert!(backend.recorded_alerts.is_empty());
    assert!(active_operations(&mut app).is_empty());
}

#[test]
fn same_frame_cancellation_prevents_execution() {
    let mut app = test_app();
    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .open_responses
        .push_back(FileDialogOutcome {
            paths: vec![PathBuf::from("/tmp/should_not_run.txt")],
            cancelled: false,
            error: None,
        });

    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(20),
        title: Some("Pick".to_string()),
        ..Default::default()
    });
    app.world_mut()
        .write_message(CancelDialogRequest { id: DialogId(20) });

    app.update();

    let completed = drain_file_completions(&mut app);
    assert_eq!(
        completed,
        vec![FileDialogCompleted {
            id: DialogId(20),
            paths: Vec::new(),
            cancelled: true,
            error: None,
        }]
    );
    assert!(
        app.world()
            .resource::<DialogTestBackend>()
            .recorded_open
            .is_empty()
    );
    assert!(active_operations(&mut app).is_empty());
}

#[test]
fn deferred_entity_lifecycle_supports_inspection_cancellation_and_resume() {
    let mut app = test_app();
    {
        let mut backend = app.world_mut().resource_mut::<DialogTestBackend>();
        backend.defer_execution = true;
        backend.alert_responses.push_back(AlertDialogOutcome {
            button_index: Some(0),
            cancelled: false,
            error: None,
        });
    }

    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(30),
        pick_directories: true,
        ..Default::default()
    });
    app.world_mut().write_message(AlertDialogRequest {
        id: DialogId(31),
        title: "Confirm".to_string(),
        message: "Proceed?".to_string(),
        kind: AlertKind::Info,
        buttons: vec!["Yes".to_string()],
    });

    app.update();

    let ops = active_operations(&mut app);
    assert_eq!(ops.len(), 2);
    assert!(ops.contains(&(
        DialogId(30),
        DialogOperation {
            kind: DialogKind::OpenFile,
            phase: DialogPhase::Running,
        }
    )));
    assert!(ops.contains(&(
        DialogId(31),
        DialogOperation {
            kind: DialogKind::Alert,
            phase: DialogPhase::Running,
        }
    )));
    assert!(drain_file_completions(&mut app).is_empty());
    assert!(drain_alert_completions(&mut app).is_empty());

    app.world_mut()
        .write_message(CancelDialogRequest { id: DialogId(30) });
    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .defer_execution = false;

    app.update();

    assert_eq!(
        drain_file_completions(&mut app),
        vec![FileDialogCompleted {
            id: DialogId(30),
            paths: Vec::new(),
            cancelled: true,
            error: None,
        }]
    );
    assert_eq!(
        drain_alert_completions(&mut app),
        vec![AlertDialogCompleted {
            id: DialogId(31),
            button_index: Some(0),
            cancelled: false,
            error: None,
        }]
    );
    assert!(active_operations(&mut app).is_empty());
}

#[test]
fn duplicate_active_dialog_id_is_rejected_across_kinds() {
    let mut app = test_app();
    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .defer_execution = true;

    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(40),
        ..Default::default()
    });
    app.world_mut().write_message(SaveFileDialogRequest {
        id: DialogId(40),
        ..Default::default()
    });
    app.world_mut().write_message(AlertDialogRequest {
        id: DialogId(40),
        title: "Conflict".to_string(),
        ..Default::default()
    });

    app.update();

    let file_done = drain_file_completions(&mut app);
    assert_eq!(file_done.len(), 1);
    assert_eq!(file_done[0].id, DialogId(40));
    assert_eq!(
        file_done[0].error,
        Some(DialogError::DuplicateActiveId { id: DialogId(40) })
    );

    let alert_done = drain_alert_completions(&mut app);
    assert_eq!(alert_done.len(), 1);
    assert_eq!(alert_done[0].id, DialogId(40));
    assert_eq!(
        alert_done[0].error,
        Some(DialogError::DuplicateActiveId { id: DialogId(40) })
    );

    assert_eq!(active_operations(&mut app).len(), 1);
}

#[test]
fn empty_test_queue_defaults_to_cancelled_and_propagates_backend_errors() {
    let mut app = test_app();

    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(50),
        ..Default::default()
    });
    app.update();

    assert_eq!(
        drain_file_completions(&mut app),
        vec![FileDialogCompleted {
            id: DialogId(50),
            paths: Vec::new(),
            cancelled: true,
            error: None,
        }]
    );

    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .save_responses
        .push_back(FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::Backend("disk full".to_string())),
        });
    app.world_mut().write_message(SaveFileDialogRequest {
        id: DialogId(51),
        ..Default::default()
    });
    app.update();

    assert_eq!(
        drain_file_completions(&mut app),
        vec![FileDialogCompleted {
            id: DialogId(51),
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::Backend("disk full".to_string())),
        }]
    );
    assert!(active_operations(&mut app).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn native_backend_on_worker_thread_reports_error_without_opening_windows() {
    let result = thread::spawn(|| {
        let mut app = App::new();
        app.add_plugins(DialogPlugin);
        app.world_mut().write_message(OpenFileDialogRequest {
            id: DialogId(60),
            ..Default::default()
        });
        app.world_mut().write_message(SaveFileDialogRequest {
            id: DialogId(61),
            ..Default::default()
        });
        app.world_mut().write_message(AlertDialogRequest {
            id: DialogId(62),
            title: "Headless".to_string(),
            message: "Worker thread".to_string(),
            kind: AlertKind::Info,
            buttons: vec!["OK".to_string()],
        });
        app.update();
        let files = drain_file_completions(&mut app);
        let alerts = drain_alert_completions(&mut app);
        (files, alerts, active_operations(&mut app))
    })
    .join()
    .expect("worker thread completed");

    assert_eq!(result.0.len(), 2);
    assert!(
        result
            .0
            .iter()
            .all(|entry| entry.error == Some(DialogError::MainThreadRequired))
    );
    assert_eq!(result.1.len(), 1);
    assert_eq!(result.1[0].error, Some(DialogError::MainThreadRequired));
    assert!(result.2.is_empty());
}
