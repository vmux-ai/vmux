use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
#[cfg(not(target_os = "ios"))]
use rfd::{
    AsyncFileDialog, AsyncMessageDialog, MessageButtons,
    MessageDialogResult as RfdMessageDialogResult, MessageLevel,
};
use vmux_ecs::{
    IoTask, IoTaskPlugin, IoTaskSet, Operation, OperationCompleted, OperationSet, OperationState,
    OperationTarget, TaskError,
};

pub struct NativeDialogPlugin;

#[derive(Resource, Default)]
struct Installed;

impl Plugin for NativeDialogPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Installed>() {
            return;
        }
        app.init_resource::<Installed>()
            .add_plugins((
                IoTaskPlugin::<FolderPickOutcome>::default(),
                IoTaskPlugin::<FilePickOutcome>::default(),
                IoTaskPlugin::<MessageDialogOutcome>::default(),
            ))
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

#[vmux_ecs::system_set]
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

#[cfg(not(target_os = "ios"))]
impl From<DialogLevel> for MessageLevel {
    fn from(level: DialogLevel) -> Self {
        match level {
            DialogLevel::Info => Self::Info,
            DialogLevel::Warning => Self::Warning,
            DialogLevel::Error => Self::Error,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogButtons {
    #[default]
    Ok,
    OkCancel,
    YesNo,
}

#[cfg(not(target_os = "ios"))]
impl From<DialogButtons> for MessageButtons {
    fn from(buttons: DialogButtons) -> Self {
        match buttons {
            DialogButtons::Ok => Self::Ok,
            DialogButtons::OkCancel => Self::OkCancel,
            DialogButtons::YesNo => Self::YesNo,
        }
    }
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
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FolderPickOutcome(pub Option<PathBuf>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FilePickOutcome(pub Vec<PathBuf>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MessageDialogOutcome(pub bool);

#[cfg(not(target_os = "ios"))]
impl From<(DialogButtons, RfdMessageDialogResult)> for MessageDialogOutcome {
    fn from((buttons, result): (DialogButtons, RfdMessageDialogResult)) -> Self {
        let accepted = match buttons {
            DialogButtons::Ok | DialogButtons::OkCancel => {
                matches!(result, RfdMessageDialogResult::Ok)
            }
            DialogButtons::YesNo => matches!(result, RfdMessageDialogResult::Yes),
        };
        Self(accepted)
    }
}

type PendingDialogData<R> = (
    Entity,
    &'static R,
    &'static mut OperationState,
    Option<&'static OperationTarget>,
);

type PendingDialogFilter<T> = (
    With<Operation>,
    Without<IoTask<T>>,
    Without<T>,
    Without<TaskError<T>>,
);

fn dispatch_folders(
    mut pending: Query<
        PendingDialogData<FolderPickRequest>,
        PendingDialogFilter<FolderPickOutcome>,
    >,
    active: Query<(&OperationTarget, &OperationState), With<IoTask<FolderPickOutcome>>>,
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
        if let Some(owner) = target.map(|target| target.entity())
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<FolderPickRequest>();
            continue;
        }
        *state = OperationState::Running;
        let request = request.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            #[cfg(not(target_os = "ios"))]
            {
                let mut dialog = AsyncFileDialog::new();
                if let Some(title) = request.title {
                    dialog = dialog.set_title(title);
                }
                if let Some(directory) = request.directory
                    && directory.is_dir()
                {
                    dialog = dialog.set_directory(directory);
                }
                let selected = dialog
                    .pick_folder()
                    .await
                    .map(|folder| folder.path().to_path_buf());
                Ok::<_, String>(FolderPickOutcome(selected))
            }
            #[cfg(target_os = "ios")]
            {
                let _ = request;
                Ok::<_, String>(FolderPickOutcome(None))
            }
        }));
    }
}

fn dispatch_files(
    mut pending: Query<PendingDialogData<FilePickRequest>, PendingDialogFilter<FilePickOutcome>>,
    active: Query<(&OperationTarget, &OperationState), With<IoTask<FilePickOutcome>>>,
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
        if let Some(owner) = target.map(|target| target.entity())
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<FilePickRequest>();
            continue;
        }
        *state = OperationState::Running;
        let request = request.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            #[cfg(not(target_os = "ios"))]
            {
                let mut dialog = AsyncFileDialog::new();
                if let Some(title) = request.title {
                    dialog = dialog.set_title(title);
                }
                if let Some(directory) = request.directory
                    && directory.is_dir()
                {
                    dialog = dialog.set_directory(directory);
                }
                let paths = if request.multiple {
                    dialog
                        .pick_files()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .map(|file| file.path().to_path_buf())
                        .collect()
                } else {
                    dialog
                        .pick_file()
                        .await
                        .map(|file| vec![file.path().to_path_buf()])
                        .unwrap_or_default()
                };
                Ok::<_, String>(FilePickOutcome(paths))
            }
            #[cfg(target_os = "ios")]
            {
                let _ = request;
                Ok::<_, String>(FilePickOutcome(Vec::new()))
            }
        }));
    }
}

fn dispatch_messages(
    mut pending: Query<
        PendingDialogData<MessageDialogRequest>,
        PendingDialogFilter<MessageDialogOutcome>,
    >,
    active: Query<(&OperationTarget, &OperationState), With<IoTask<MessageDialogOutcome>>>,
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
        if let Some(owner) = target.map(|target| target.entity())
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<MessageDialogRequest>();
            continue;
        }
        *state = OperationState::Running;
        let request = request.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            #[cfg(not(target_os = "ios"))]
            {
                let result = AsyncMessageDialog::new()
                    .set_level(MessageLevel::from(request.level))
                    .set_title(request.title)
                    .set_description(request.description)
                    .set_buttons(MessageButtons::from(request.buttons))
                    .show()
                    .await;
                Ok::<_, String>(MessageDialogOutcome::from((request.buttons, result)))
            }
            #[cfg(target_os = "ios")]
            {
                let _ = request;
                Ok::<_, String>(MessageDialogOutcome(false))
            }
        }));
    }
}

fn cancel_tasks(
    tasks: Query<
        (Entity, &OperationState),
        Or<(
            With<IoTask<FolderPickOutcome>>,
            With<IoTask<FilePickOutcome>>,
            With<IoTask<MessageDialogOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, state) in &tasks {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands.entity(entity).try_remove::<(
            IoTask<FolderPickOutcome>,
            IoTask<FilePickOutcome>,
            IoTask<MessageDialogOutcome>,
            FolderPickRequest,
            FilePickRequest,
            MessageDialogRequest,
        )>();
    }
}

fn collect_folders(
    succeeded: Query<(Entity, &OperationState), Added<FolderPickOutcome>>,
    failed: Query<
        (Entity, &OperationState, &TaskError<FolderPickOutcome>),
        Added<TaskError<FolderPickOutcome>>,
    >,
    mut commands: Commands,
) {
    for (entity, state) in &succeeded {
        commands.entity(entity).try_remove::<FolderPickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::ok(entity));
        } else {
            commands.entity(entity).try_remove::<FolderPickOutcome>();
        }
    }
    for (entity, state, error) in &failed {
        commands.entity(entity).try_remove::<FolderPickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
        } else {
            commands
                .entity(entity)
                .try_remove::<TaskError<FolderPickOutcome>>();
        }
    }
}

fn collect_files(
    succeeded: Query<(Entity, &OperationState), Added<FilePickOutcome>>,
    failed: Query<
        (Entity, &OperationState, &TaskError<FilePickOutcome>),
        Added<TaskError<FilePickOutcome>>,
    >,
    mut commands: Commands,
) {
    for (entity, state) in &succeeded {
        commands.entity(entity).try_remove::<FilePickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::ok(entity));
        } else {
            commands.entity(entity).try_remove::<FilePickOutcome>();
        }
    }
    for (entity, state, error) in &failed {
        commands.entity(entity).try_remove::<FilePickRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
        } else {
            commands
                .entity(entity)
                .try_remove::<TaskError<FilePickOutcome>>();
        }
    }
}

fn collect_messages(
    succeeded: Query<(Entity, &OperationState), Added<MessageDialogOutcome>>,
    failed: Query<
        (Entity, &OperationState, &TaskError<MessageDialogOutcome>),
        Added<TaskError<MessageDialogOutcome>>,
    >,
    mut commands: Commands,
) {
    for (entity, state) in &succeeded {
        commands.entity(entity).try_remove::<MessageDialogRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::ok(entity));
        } else {
            commands.entity(entity).try_remove::<MessageDialogOutcome>();
        }
    }
    for (entity, state, error) in &failed {
        commands.entity(entity).try_remove::<MessageDialogRequest>();
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
        } else {
            commands
                .entity(entity)
                .try_remove::<TaskError<MessageDialogOutcome>>();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use bevy_tasks::{TaskPoolBuilder, futures_lite::future};
    use vmux_ecs::OperationBundle;
    use vmux_test::{TestCorePlugins, TestDriver, TestJobWake};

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
        app.add_plugins((TestCorePlugins, NativeDialogPlugin, NativeDialogPlugin));
        let owner = app.world_mut().spawn_empty().id();
        let active = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder").running(),
                OperationTarget::new(owner),
                IoTask::new(pool.spawn(future::pending::<Result<FolderPickOutcome, String>>())),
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
            TestDriver(&mut app).operation_state(active),
            Some(OperationState::Running)
        );
        TestDriver(&mut app).assert_operation(duplicate, OperationState::Canceled);
        assert!(app.world().get::<FolderPickRequest>(duplicate).is_none());
    }

    #[test]
    fn canceling_dialog_operation_drops_in_flight_task() {
        let pool = TaskPoolBuilder::new().num_threads(1).build();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (dropped_tx, dropped_rx) = mpsc::sync_channel(1);
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, NativeDialogPlugin));

        let entity = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message").running(),
                IoTask::new(pool.spawn(async move {
                    let _notice = DropNotice(dropped_tx);
                    started_tx.send(()).unwrap();
                    future::pending::<Result<MessageDialogOutcome, String>>().await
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
                .get::<IoTask<MessageDialogOutcome>>(entity)
                .is_none()
        );
    }

    #[test]
    fn completed_and_failed_dialogs_deliver_results_and_wake_job_wake() {
        let pool = TaskPoolBuilder::new().num_threads(1).build();
        let (wake, wake_rx) = TestJobWake::channel(8);
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, NativeDialogPlugin))
            .insert_resource(wake);

        let picked = PathBuf::from("/tmp/example-project");
        let expected = picked.clone();
        let folder_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder").running(),
                IoTask::new(
                    pool.spawn(async move { Ok::<_, String>(FolderPickOutcome(Some(picked))) }),
                ),
            ))
            .id();
        let file_op =
            app.world_mut()
                .spawn((
                    OperationBundle::named("dialog.files").running(),
                    IoTask::new(pool.spawn(async {
                        Ok::<_, String>(FilePickOutcome(vec![PathBuf::from("/a")]))
                    })),
                ))
                .id();
        let msg_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message").running(),
                IoTask::new(
                    pool.spawn(async { Err::<MessageDialogOutcome, String>("closed".into()) }),
                ),
            ))
            .id();

        wake_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        TestDriver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world.get::<OperationState>(folder_op) == Some(&OperationState::Succeeded)
                    && world.get::<OperationState>(file_op) == Some(&OperationState::Succeeded)
                    && world.get::<OperationState>(msg_op) == Some(&OperationState::Failed)
            })
            .unwrap();

        assert_eq!(
            app.world().get::<FolderPickOutcome>(folder_op),
            Some(&FolderPickOutcome(Some(expected)))
        );
        assert_eq!(
            app.world().get::<FilePickOutcome>(file_op),
            Some(&FilePickOutcome(vec![PathBuf::from("/a")]))
        );
    }

    #[test]
    fn canceled_dialog_strips_late_result() {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, NativeDialogPlugin));
        let owner = app.world_mut().spawn_empty().id();
        let canceled = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder"),
                OperationTarget::new(owner),
                FolderPickOutcome(Some(PathBuf::from("/tmp/stale"))),
            ))
            .insert(OperationState::Canceled)
            .id();

        app.update();

        assert!(app.world().get::<FolderPickOutcome>(canceled).is_none());
        TestDriver(&mut app).assert_operation(canceled, OperationState::Canceled);
    }
}
