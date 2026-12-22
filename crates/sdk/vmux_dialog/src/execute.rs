use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;

use crate::DialogSet;
use crate::model::{
    AlertDialogCompleted, AlertDialogOutcome, AlertDialogRequest, DialogBackend, DialogId,
    DialogOperation, DialogPhase, DialogTestBackend, FileDialogCompleted, FileDialogOutcome,
    OpenFileDialogRequest, SaveFileDialogRequest,
};
use crate::platform::{DialogPlatform, Host};

pub(crate) struct ExecutePlugin;

impl Plugin for ExecutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (open_files, save_files, alerts).in_set(DialogSet::Execute),
        )
        .add_systems(PostUpdate, retire.in_set(DialogSet::Retire));
    }
}

fn open_files(
    mut commands: Commands,
    backend: Res<DialogBackend>,
    mut test_backend: ResMut<DialogTestBackend>,
    mut pending: Query<(
        Entity,
        &DialogId,
        &mut DialogOperation,
        &OpenFileDialogRequest,
    )>,
    mut completed: MessageWriter<FileDialogCompleted>,
) {
    for (entity, id, mut op, request) in &mut pending {
        if !matches!(op.phase, DialogPhase::Pending | DialogPhase::Running) {
            continue;
        }
        let outcome = match *backend {
            DialogBackend::Test => {
                if op.phase == DialogPhase::Pending {
                    test_backend.recorded_open.push(request.clone());
                }
                if test_backend.defer_execution {
                    op.phase = DialogPhase::Running;
                    continue;
                }
                test_backend
                    .open_responses
                    .pop_front()
                    .unwrap_or(FileDialogOutcome {
                        paths: Vec::new(),
                        cancelled: true,
                        error: None,
                    })
            }
            DialogBackend::Native => {
                op.phase = DialogPhase::Running;
                Host::open_file(request)
            }
        };
        op.phase = if outcome.error.is_some() {
            DialogPhase::Failed
        } else if outcome.cancelled {
            DialogPhase::Cancelled
        } else {
            DialogPhase::Completed
        };
        commands.entity(entity).remove::<OpenFileDialogRequest>();
        completed.write(FileDialogCompleted {
            id: *id,
            paths: outcome.paths,
            cancelled: outcome.cancelled,
            error: outcome.error,
        });
    }
}

fn save_files(
    mut commands: Commands,
    backend: Res<DialogBackend>,
    mut test_backend: ResMut<DialogTestBackend>,
    mut pending: Query<(
        Entity,
        &DialogId,
        &mut DialogOperation,
        &SaveFileDialogRequest,
    )>,
    mut completed: MessageWriter<FileDialogCompleted>,
) {
    for (entity, id, mut op, request) in &mut pending {
        if !matches!(op.phase, DialogPhase::Pending | DialogPhase::Running) {
            continue;
        }
        let outcome = match *backend {
            DialogBackend::Test => {
                if op.phase == DialogPhase::Pending {
                    test_backend.recorded_save.push(request.clone());
                }
                if test_backend.defer_execution {
                    op.phase = DialogPhase::Running;
                    continue;
                }
                test_backend
                    .save_responses
                    .pop_front()
                    .unwrap_or(FileDialogOutcome {
                        paths: Vec::new(),
                        cancelled: true,
                        error: None,
                    })
            }
            DialogBackend::Native => {
                op.phase = DialogPhase::Running;
                Host::save_file(request)
            }
        };
        op.phase = if outcome.error.is_some() {
            DialogPhase::Failed
        } else if outcome.cancelled {
            DialogPhase::Cancelled
        } else {
            DialogPhase::Completed
        };
        commands.entity(entity).remove::<SaveFileDialogRequest>();
        completed.write(FileDialogCompleted {
            id: *id,
            paths: outcome.paths,
            cancelled: outcome.cancelled,
            error: outcome.error,
        });
    }
}

fn alerts(
    mut commands: Commands,
    backend: Res<DialogBackend>,
    mut test_backend: ResMut<DialogTestBackend>,
    mut pending: Query<(Entity, &DialogId, &mut DialogOperation, &AlertDialogRequest)>,
    mut completed: MessageWriter<AlertDialogCompleted>,
) {
    for (entity, id, mut op, request) in &mut pending {
        if !matches!(op.phase, DialogPhase::Pending | DialogPhase::Running) {
            continue;
        }
        let outcome = match *backend {
            DialogBackend::Test => {
                if op.phase == DialogPhase::Pending {
                    test_backend.recorded_alerts.push(request.clone());
                }
                if test_backend.defer_execution {
                    op.phase = DialogPhase::Running;
                    continue;
                }
                test_backend
                    .alert_responses
                    .pop_front()
                    .unwrap_or(AlertDialogOutcome {
                        button_index: None,
                        cancelled: true,
                        error: None,
                    })
            }
            DialogBackend::Native => {
                op.phase = DialogPhase::Running;
                Host::alert(request)
            }
        };
        op.phase = if outcome.error.is_some() {
            DialogPhase::Failed
        } else if outcome.cancelled {
            DialogPhase::Cancelled
        } else {
            DialogPhase::Completed
        };
        commands.entity(entity).remove::<AlertDialogRequest>();
        completed.write(AlertDialogCompleted {
            id: *id,
            button_index: outcome.button_index,
            cancelled: outcome.cancelled,
            error: outcome.error,
        });
    }
}

fn retire(mut commands: Commands, operations: Query<(Entity, &DialogOperation)>) {
    for (entity, op) in &operations {
        if matches!(
            op.phase,
            DialogPhase::Completed | DialogPhase::Cancelled | DialogPhase::Failed
        ) {
            commands.entity(entity).despawn();
        }
    }
}
