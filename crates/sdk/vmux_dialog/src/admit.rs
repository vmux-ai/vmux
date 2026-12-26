use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::DialogSet;
use crate::model::{
    AlertDialogCompleted, AlertDialogRequest, CancelDialogRequest, DialogError, DialogId,
    DialogKind, DialogOperation, DialogPhase, FileDialogCompleted, OpenFileDialogRequest,
    PendingAlertDialog, PendingOpenFileDialog, PendingSaveFileDialog, SaveFileDialogRequest,
};

pub(crate) struct AdmitPlugin;

impl Plugin for AdmitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (open_files, ApplyDeferred, save_files, ApplyDeferred, alerts)
                .chain()
                .in_set(DialogSet::Admit),
        )
        .add_systems(Update, cancel.in_set(DialogSet::Cancel));
    }
}

fn open_files(
    mut commands: Commands,
    mut requests: MessageReader<OpenFileDialogRequest>,
    active: Query<(&DialogId, &DialogOperation)>,
    mut completed: MessageWriter<FileDialogCompleted>,
) {
    let mut active_ids = HashSet::new();
    for (id, op) in &active {
        if matches!(op.phase, DialogPhase::Pending | DialogPhase::Running) {
            active_ids.insert(*id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.id) {
            completed.write(FileDialogCompleted {
                id: request.id,
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::DuplicateActiveId { id: request.id }),
            });
            continue;
        }
        match OpenFileDialogRequest::try_from(request) {
            Ok(validated) => {
                active_ids.insert(validated.id);
                commands.spawn((
                    validated.id,
                    DialogOperation {
                        kind: DialogKind::OpenFile,
                        phase: DialogPhase::Pending,
                    },
                    PendingOpenFileDialog(validated),
                ));
            }
            Err(error) => {
                completed.write(FileDialogCompleted {
                    id: request.id,
                    paths: Vec::new(),
                    cancelled: false,
                    error: Some(error),
                });
            }
        }
    }
}

fn save_files(
    mut commands: Commands,
    mut requests: MessageReader<SaveFileDialogRequest>,
    active: Query<(&DialogId, &DialogOperation)>,
    mut completed: MessageWriter<FileDialogCompleted>,
) {
    let mut active_ids = HashSet::new();
    for (id, op) in &active {
        if matches!(op.phase, DialogPhase::Pending | DialogPhase::Running) {
            active_ids.insert(*id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.id) {
            completed.write(FileDialogCompleted {
                id: request.id,
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::DuplicateActiveId { id: request.id }),
            });
            continue;
        }
        match SaveFileDialogRequest::try_from(request) {
            Ok(validated) => {
                active_ids.insert(validated.id);
                commands.spawn((
                    validated.id,
                    DialogOperation {
                        kind: DialogKind::SaveFile,
                        phase: DialogPhase::Pending,
                    },
                    PendingSaveFileDialog(validated),
                ));
            }
            Err(error) => {
                completed.write(FileDialogCompleted {
                    id: request.id,
                    paths: Vec::new(),
                    cancelled: false,
                    error: Some(error),
                });
            }
        }
    }
}

fn alerts(
    mut commands: Commands,
    mut requests: MessageReader<AlertDialogRequest>,
    active: Query<(&DialogId, &DialogOperation)>,
    mut completed: MessageWriter<AlertDialogCompleted>,
) {
    let mut active_ids = HashSet::new();
    for (id, op) in &active {
        if matches!(op.phase, DialogPhase::Pending | DialogPhase::Running) {
            active_ids.insert(*id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.id) {
            completed.write(AlertDialogCompleted {
                id: request.id,
                button_index: None,
                cancelled: false,
                error: Some(DialogError::DuplicateActiveId { id: request.id }),
            });
            continue;
        }
        match AlertDialogRequest::try_from(request) {
            Ok(validated) => {
                active_ids.insert(validated.id);
                commands.spawn((
                    validated.id,
                    DialogOperation {
                        kind: DialogKind::Alert,
                        phase: DialogPhase::Pending,
                    },
                    PendingAlertDialog(validated),
                ));
            }
            Err(error) => {
                completed.write(AlertDialogCompleted {
                    id: request.id,
                    button_index: None,
                    cancelled: false,
                    error: Some(error),
                });
            }
        }
    }
}

fn cancel(
    mut commands: Commands,
    mut requests: MessageReader<CancelDialogRequest>,
    mut active: Query<(Entity, &DialogId, &mut DialogOperation)>,
    mut file_completed: MessageWriter<FileDialogCompleted>,
    mut alert_completed: MessageWriter<AlertDialogCompleted>,
) {
    let mut cancelled_ids = HashSet::new();
    for request in requests.read() {
        cancelled_ids.insert(request.id);
    }
    if cancelled_ids.is_empty() {
        return;
    }
    for (entity, id, mut op) in &mut active {
        if !matches!(op.phase, DialogPhase::Pending | DialogPhase::Running)
            || !cancelled_ids.contains(id)
        {
            continue;
        }
        op.phase = DialogPhase::Cancelled;
        commands.entity(entity).remove::<(
            PendingOpenFileDialog,
            PendingSaveFileDialog,
            PendingAlertDialog,
        )>();
        match op.kind {
            DialogKind::OpenFile | DialogKind::SaveFile => {
                file_completed.write(FileDialogCompleted {
                    id: *id,
                    paths: Vec::new(),
                    cancelled: true,
                    error: None,
                });
            }
            DialogKind::Alert => {
                alert_completed.write(AlertDialogCompleted {
                    id: *id,
                    button_index: None,
                    cancelled: true,
                    error: None,
                });
            }
        }
    }
}
