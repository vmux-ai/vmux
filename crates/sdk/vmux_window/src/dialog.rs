use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{
    IoTask, IoTaskPlugin, IoTaskSet, Operation, OperationCompleted, OperationPlugin, OperationSet,
    OperationState, OperationTarget, TaskError,
};

use crate::driver::dialog::NativeDialog;

pub struct NativeDialogPlugin;

#[derive(Resource, Default)]
struct Installed;

impl Plugin for NativeDialogPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Installed>() {
            return;
        }
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        app.init_resource::<Installed>()
            .add_plugins(IoTaskPlugin::<(
                FolderPickResult,
                FilePickResult,
                MessageDialogResult,
            )>::default())
            .configure_sets(Update, NativeDialogSet::Dispatch.after(OperationSet::Admit))
            .configure_sets(
                Update,
                NativeDialogSet::Collect
                    .after(IoTaskSet::all())
                    .after(NativeDialogSet::Dispatch),
            )
            .add_systems(
                Update,
                (dispatch_folders, dispatch_files, dispatch_messages)
                    .in_set(NativeDialogSet::Dispatch),
            )
            .add_systems(
                Update,
                (
                    cancel_tasks,
                    collect_folders,
                    collect_files,
                    collect_messages,
                )
                    .chain()
                    .in_set(NativeDialogSet::Collect),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeDialogSet {
    Dispatch,
    Collect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogLevel {
    #[default]
    Info,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogButtons {
    #[default]
    Ok,
    OkCancel,
    YesNo,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderPickRequest {
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
}

impl FolderPickRequest {
    pub fn titled(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn in_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directory = Some(directory.into());
        self
    }

    pub async fn pick(self) -> Option<PathBuf> {
        NativeDialog::pick_folder(self)
            .await
            .ok()
            .and_then(|result| result.0)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePickRequest {
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
    pub multiple: bool,
}

impl FilePickRequest {
    pub fn titled(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn in_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directory = Some(directory.into());
        self
    }

    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MessageDialogRequest {
    pub title: String,
    pub description: String,
    pub level: DialogLevel,
    pub buttons: DialogButtons,
}

impl MessageDialogRequest {
    pub fn new(title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            level: DialogLevel::Info,
            buttons: DialogButtons::Ok,
        }
    }

    pub fn level(mut self, level: DialogLevel) -> Self {
        self.level = level;
        self
    }

    pub fn buttons(mut self, buttons: DialogButtons) -> Self {
        self.buttons = buttons;
        self
    }

    pub fn show_blocking(self) -> bool {
        NativeDialog::show_message_blocking(self)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FolderPickResult(pub Option<PathBuf>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FilePickResult(pub Vec<PathBuf>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MessageDialogResult(pub bool);

type PendingDialog<'w, 's, R, T> = Query<
    'w,
    's,
    (
        Entity,
        &'static R,
        &'static mut OperationState,
        Option<&'static OperationTarget>,
    ),
    (
        With<Operation>,
        Without<IoTask<T>>,
        Without<T>,
        Without<TaskError<T>>,
    ),
>;

type ActiveTargets<'w, 's, T> =
    Query<'w, 's, (&'static OperationTarget, &'static OperationState), With<IoTask<T>>>;

type CanceledDialogs<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static OperationState),
    Or<(
        With<IoTask<FolderPickResult>>,
        With<IoTask<FilePickResult>>,
        With<IoTask<MessageDialogResult>>,
    )>,
>;

type FailedDialogs<'w, 's, T> =
    Query<'w, 's, (Entity, &'static OperationState, &'static TaskError<T>), Added<TaskError<T>>>;

fn dispatch_folders(
    mut pending: PendingDialog<FolderPickRequest, FolderPickResult>,
    active: ActiveTargets<FolderPickResult>,
    mut commands: Commands,
) {
    let mut busy: HashSet<Entity> = active
        .iter()
        .filter(|(_, state)| matches!(state, OperationState::Pending | OperationState::Running))
        .map(|(target, _)| target.entity())
        .collect();
    for (entity, request, mut state, target) in &mut pending {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(owner) = target.map(OperationTarget::entity)
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<FolderPickRequest>();
            continue;
        }
        *state = OperationState::Running;
        commands
            .entity(entity)
            .insert(IoTask::spawn(NativeDialog::pick_folder(request.clone())));
    }
}

fn dispatch_files(
    mut pending: PendingDialog<FilePickRequest, FilePickResult>,
    active: ActiveTargets<FilePickResult>,
    mut commands: Commands,
) {
    let mut busy: HashSet<Entity> = active
        .iter()
        .filter(|(_, state)| matches!(state, OperationState::Pending | OperationState::Running))
        .map(|(target, _)| target.entity())
        .collect();
    for (entity, request, mut state, target) in &mut pending {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(owner) = target.map(OperationTarget::entity)
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<FilePickRequest>();
            continue;
        }
        *state = OperationState::Running;
        commands
            .entity(entity)
            .insert(IoTask::spawn(NativeDialog::pick_files(request.clone())));
    }
}

fn dispatch_messages(
    mut pending: PendingDialog<MessageDialogRequest, MessageDialogResult>,
    active: ActiveTargets<MessageDialogResult>,
    mut commands: Commands,
) {
    let mut busy: HashSet<Entity> = active
        .iter()
        .filter(|(_, state)| matches!(state, OperationState::Pending | OperationState::Running))
        .map(|(target, _)| target.entity())
        .collect();
    for (entity, request, mut state, target) in &mut pending {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(owner) = target.map(OperationTarget::entity)
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<MessageDialogRequest>();
            continue;
        }
        *state = OperationState::Running;
        commands
            .entity(entity)
            .insert(IoTask::spawn(NativeDialog::show_message(request.clone())));
    }
}

fn cancel_tasks(tasks: CanceledDialogs, mut commands: Commands) {
    for (entity, state) in &tasks {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands.entity(entity).try_remove::<(
            IoTask<FolderPickResult>,
            IoTask<FilePickResult>,
            IoTask<MessageDialogResult>,
            FolderPickRequest,
            FilePickRequest,
            MessageDialogRequest,
        )>();
    }
}

fn collect_folders(
    succeeded: Query<(Entity, &OperationState), Added<FolderPickResult>>,
    failed: FailedDialogs<FolderPickResult>,
    mut commands: Commands,
) {
    for (entity, state) in &succeeded {
        commands.entity(entity).try_remove::<FolderPickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::ok(entity));
        } else {
            commands.entity(entity).try_remove::<FolderPickResult>();
        }
    }
    for (entity, state, error) in &failed {
        commands.entity(entity).try_remove::<FolderPickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
        } else {
            commands
                .entity(entity)
                .try_remove::<TaskError<FolderPickResult>>();
        }
    }
}

fn collect_files(
    succeeded: Query<(Entity, &OperationState), Added<FilePickResult>>,
    failed: FailedDialogs<FilePickResult>,
    mut commands: Commands,
) {
    for (entity, state) in &succeeded {
        commands.entity(entity).try_remove::<FilePickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::ok(entity));
        } else {
            commands.entity(entity).try_remove::<FilePickResult>();
        }
    }
    for (entity, state, error) in &failed {
        commands.entity(entity).try_remove::<FilePickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
        } else {
            commands
                .entity(entity)
                .try_remove::<TaskError<FilePickResult>>();
        }
    }
}

fn collect_messages(
    succeeded: Query<(Entity, &OperationState), Added<MessageDialogResult>>,
    failed: FailedDialogs<MessageDialogResult>,
    mut commands: Commands,
) {
    for (entity, state) in &succeeded {
        commands.entity(entity).try_remove::<MessageDialogRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::ok(entity));
        } else {
            commands.entity(entity).try_remove::<MessageDialogResult>();
        }
    }
    for (entity, state, error) in &failed {
        commands.entity(entity).try_remove::<MessageDialogRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
        } else {
            commands
                .entity(entity)
                .try_remove::<TaskError<MessageDialogResult>>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use bevy_tasks::{TaskPoolBuilder, futures_lite::future};
    use vmux_ecs::OperationBundle;
    use vmux_test::{TestAppExt, TestJobWake};

    use super::*;

    struct DropNotice(mpsc::SyncSender<()>);

    impl Drop for DropNotice {
        fn drop(&mut self) {
            let _ = self.0.try_send(());
        }
    }

    #[test]
    fn duplicate_folder_pick_for_same_owner_is_canceled_while_first_is_active() {
        let pool = TaskPoolBuilder::new().num_threads(1).build();
        let mut app = App::new();
        app.add_plugins((NativeDialogPlugin, NativeDialogPlugin));
        let owner = app.world_mut().spawn_empty().id();
        let active = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder").running(),
                OperationTarget::new(owner),
                IoTask::new(pool.spawn(future::pending::<Result<FolderPickResult, String>>())),
            ))
            .id();
        let duplicate = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder"),
                OperationTarget::new(owner),
                FolderPickRequest::default().titled("Choose"),
            ))
            .id();

        app.update();

        assert_eq!(
            app.world().get::<OperationState>(active),
            Some(&OperationState::Running)
        );
        assert_eq!(
            app.world().get::<OperationState>(duplicate),
            Some(&OperationState::Canceled)
        );
        assert!(app.world().get::<FolderPickRequest>(duplicate).is_none());
    }

    #[test]
    fn canceling_dialog_operation_drops_in_flight_task() {
        let pool = TaskPoolBuilder::new().num_threads(1).build();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (dropped_tx, dropped_rx) = mpsc::sync_channel(1);
        let mut app = App::new();
        app.add_plugins(NativeDialogPlugin);

        let entity = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message").running(),
                IoTask::new(pool.spawn(async move {
                    let _notice = DropNotice(dropped_tx);
                    started_tx.send(()).unwrap();
                    future::pending::<Result<MessageDialogResult, String>>().await
                })),
            ))
            .id();
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        app.world_mut()
            .entity_mut(entity)
            .insert(OperationState::Canceled);
        app.update();

        dropped_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            app.world()
                .get::<IoTask<MessageDialogResult>>(entity)
                .is_none()
        );
    }

    #[test]
    fn completed_and_failed_dialogs_deliver_results_and_wake_job_wake() {
        let pool = TaskPoolBuilder::new().num_threads(1).build();
        let (wake, wake_rx) = TestJobWake::channel(8);
        let mut app = App::new();
        app.add_plugins(NativeDialogPlugin).insert_resource(wake);

        let picked = PathBuf::from("/tmp/example-project");
        let expected = picked.clone();
        let folder_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder").running(),
                IoTask::new(
                    pool.spawn(async move { Ok::<_, String>(FolderPickResult(Some(picked))) }),
                ),
            ))
            .id();
        let file_op =
            app.world_mut()
                .spawn((
                    OperationBundle::named("dialog.files").running(),
                    IoTask::new(pool.spawn(async {
                        Ok::<_, String>(FilePickResult(vec![PathBuf::from("/a")]))
                    })),
                ))
                .id();
        let msg_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message").running(),
                IoTask::new(
                    pool.spawn(async { Err::<MessageDialogResult, String>("closed".into()) }),
                ),
            ))
            .id();

        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        app.drive_until(Duration::from_secs(2), |world| {
            world.get::<OperationState>(folder_op) == Some(&OperationState::Succeeded)
                && world.get::<OperationState>(file_op) == Some(&OperationState::Succeeded)
                && world.get::<OperationState>(msg_op) == Some(&OperationState::Failed)
        })
        .unwrap();

        assert_eq!(
            app.world().get::<FolderPickResult>(folder_op),
            Some(&FolderPickResult(Some(expected)))
        );
        assert_eq!(
            app.world().get::<FilePickResult>(file_op),
            Some(&FilePickResult(vec![PathBuf::from("/a")]))
        );
    }

    #[test]
    fn canceled_dialog_strips_late_result_and_does_not_block_same_owner_replacement() {
        let mut app = App::new();
        app.add_plugins(NativeDialogPlugin);
        let owner = app.world_mut().spawn_empty().id();
        let canceled = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder"),
                OperationTarget::new(owner),
                FolderPickResult(Some(PathBuf::from("/tmp/stale"))),
            ))
            .insert(OperationState::Canceled)
            .id();

        app.update();

        assert!(app.world().get::<FolderPickResult>(canceled).is_none());
        assert_eq!(
            app.world().get::<OperationState>(canceled),
            Some(&OperationState::Canceled)
        );
    }
}
