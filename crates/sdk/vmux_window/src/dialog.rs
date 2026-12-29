use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    JobWake, Operation, OperationCompleted, OperationSet, OperationState, OperationTarget,
};

pub use model::{
    AlertDialogCompleted, AlertDialogOutcome, AlertDialogRequest, AlertKind, CancelDialogRequest,
    DialogBackend, DialogError, DialogId, DialogKind, DialogOperation, DialogPhase,
    DialogTestBackend, FileDialogCompleted, FileDialogOutcome, FileFilter, OpenFileDialogRequest,
    SaveFileDialogRequest,
};
pub use plugin::{DialogPlugin, DialogSet};

mod admit;
mod execute;
pub(crate) mod model;
mod plugin;

pub struct NativeDialogPlugin;

#[derive(Resource, Default)]
struct Installed;

impl Plugin for NativeDialogPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Installed>() {
            return;
        }
        app.init_resource::<Installed>()
            .add_plugins(DialogPlugin)
            .configure_sets(Update, DialogSet::Admit.after(OperationSet::Admit))
            .configure_sets(Update, NativeDialogSet::Collect.after(DialogSet::Execute))
            .configure_sets(
                Update,
                NativeDialogSet::Dispatch.after(NativeDialogSet::Collect),
            )
            .add_systems(
                Update,
                cancel_active
                    .after(OperationSet::Admit)
                    .before(DialogSet::Cancel),
            )
            .add_systems(
                Update,
                (
                    strip_canceled_outcomes,
                    collect_file_outcomes,
                    collect_message_outcomes,
                )
                    .chain()
                    .in_set(NativeDialogSet::Collect),
            )
            .add_systems(
                Update,
                (start_folders, start_files, start_messages)
                    .chain()
                    .in_set(NativeDialogSet::Dispatch),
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

impl From<DialogLevel> for AlertKind {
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

impl From<DialogButtons> for Vec<String> {
    fn from(buttons: DialogButtons) -> Self {
        match buttons {
            DialogButtons::Ok => vec!["OK".to_string()],
            DialogButtons::OkCancel => vec!["OK".to_string(), "Cancel".to_string()],
            DialogButtons::YesNo => vec!["Yes".to_string(), "No".to_string()],
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderPickSpec {
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
}

impl FolderPickSpec {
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
pub struct FilePickSpec {
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
    pub multiple: bool,
}

impl FilePickSpec {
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
pub struct MessageDialogSpec {
    pub title: String,
    pub description: String,
    pub level: DialogLevel,
    pub buttons: DialogButtons,
}

impl MessageDialogSpec {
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

impl From<MessageDialogSpec> for MessageDialogOutcome {
    fn from(request: MessageDialogSpec) -> Self {
        let mut app = App::new();
        app.add_plugins(DialogPlugin);
        app.world_mut().write_message(AlertDialogRequest {
            id: DialogId(1),
            title: request.title,
            message: request.description,
            kind: AlertKind::from(request.level),
            buttons: Vec::<String>::from(request.buttons),
        });
        app.update();
        let accepted = app
            .world()
            .resource::<Messages<AlertDialogCompleted>>()
            .iter_current_update_messages()
            .find(|completed| completed.id == DialogId(1))
            .is_some_and(|completed| {
                !completed.cancelled
                    && completed.error.is_none()
                    && completed.button_index == Some(0)
            });
        Self(accepted)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveDialogKind {
    Folder,
    File,
    Message,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveDialog {
    id: DialogId,
    kind: ActiveDialogKind,
}

fn cancel_active(
    active: Query<(Entity, &ActiveDialog, &OperationState)>,
    mut cancel_requests: MessageWriter<CancelDialogRequest>,
    mut commands: Commands,
) {
    for (entity, dialog, state) in &active {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        cancel_requests.write(CancelDialogRequest { id: dialog.id });
        commands.entity(entity).try_remove::<(
            ActiveDialog,
            FolderPickSpec,
            FilePickSpec,
            MessageDialogSpec,
        )>();
    }
}

fn start_folders(
    mut pending: Query<
        (
            Entity,
            &FolderPickSpec,
            &mut OperationState,
            Option<&OperationTarget>,
        ),
        (
            With<Operation>,
            Without<ActiveDialog>,
            Without<FolderPickOutcome>,
        ),
    >,
    active: Query<(&OperationTarget, &OperationState, &ActiveDialog)>,
    mut requests: MessageWriter<OpenFileDialogRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut busy: HashSet<Entity> = active
        .iter()
        .filter(|(_, state, dialog)| {
            dialog.kind == ActiveDialogKind::Folder
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .map(|(target, _, _)| target.entity())
        .collect();
    let mut dispatched = false;
    for (entity, request, mut state, target) in &mut pending {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(owner) = target.map(|target| target.entity())
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<FolderPickSpec>();
            continue;
        }
        *state = OperationState::Running;
        let id = DialogId(entity.to_bits());
        commands.entity(entity).insert(ActiveDialog {
            id,
            kind: ActiveDialogKind::Folder,
        });
        requests.write(OpenFileDialogRequest {
            id,
            title: request.title.clone(),
            directory: request.directory.clone().filter(|dir| dir.is_dir()),
            filters: Vec::new(),
            multiple: false,
            pick_directories: true,
        });
        dispatched = true;
    }
    if dispatched && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn start_files(
    mut pending: Query<
        (
            Entity,
            &FilePickSpec,
            &mut OperationState,
            Option<&OperationTarget>,
        ),
        (
            With<Operation>,
            Without<ActiveDialog>,
            Without<FilePickOutcome>,
        ),
    >,
    active: Query<(&OperationTarget, &OperationState, &ActiveDialog)>,
    mut requests: MessageWriter<OpenFileDialogRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut busy: HashSet<Entity> = active
        .iter()
        .filter(|(_, state, dialog)| {
            dialog.kind == ActiveDialogKind::File
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .map(|(target, _, _)| target.entity())
        .collect();
    let mut dispatched = false;
    for (entity, request, mut state, target) in &mut pending {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(owner) = target.map(|target| target.entity())
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<FilePickSpec>();
            continue;
        }
        *state = OperationState::Running;
        let id = DialogId(entity.to_bits());
        commands.entity(entity).insert(ActiveDialog {
            id,
            kind: ActiveDialogKind::File,
        });
        requests.write(OpenFileDialogRequest {
            id,
            title: request.title.clone(),
            directory: request.directory.clone().filter(|dir| dir.is_dir()),
            filters: Vec::new(),
            multiple: request.multiple,
            pick_directories: false,
        });
        dispatched = true;
    }
    if dispatched && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn start_messages(
    mut pending: Query<
        (
            Entity,
            &MessageDialogSpec,
            &mut OperationState,
            Option<&OperationTarget>,
        ),
        (
            With<Operation>,
            Without<ActiveDialog>,
            Without<MessageDialogOutcome>,
        ),
    >,
    active: Query<(&OperationTarget, &OperationState, &ActiveDialog)>,
    mut requests: MessageWriter<AlertDialogRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut busy: HashSet<Entity> = active
        .iter()
        .filter(|(_, state, dialog)| {
            dialog.kind == ActiveDialogKind::Message
                && matches!(state, OperationState::Pending | OperationState::Running)
        })
        .map(|(target, _, _)| target.entity())
        .collect();
    let mut dispatched = false;
    for (entity, request, mut state, target) in &mut pending {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(owner) = target.map(|target| target.entity())
            && !busy.insert(owner)
        {
            *state = OperationState::Canceled;
            commands.entity(entity).remove::<MessageDialogSpec>();
            continue;
        }
        *state = OperationState::Running;
        let id = DialogId(entity.to_bits());
        commands.entity(entity).insert(ActiveDialog {
            id,
            kind: ActiveDialogKind::Message,
        });
        requests.write(AlertDialogRequest {
            id,
            title: request.title.clone(),
            message: request.description.clone(),
            kind: AlertKind::from(request.level),
            buttons: Vec::<String>::from(request.buttons),
        });
        dispatched = true;
    }
    if dispatched && let Some(wake) = wake.as_deref() {
        wake.0.wake_by_ref();
    }
}

fn collect_file_outcomes(
    mut completed: MessageReader<FileDialogCompleted>,
    active: Query<(Entity, &ActiveDialog, &OperationState)>,
    mut commands: Commands,
) {
    for event in completed.read() {
        let Some((entity, dialog, state)) =
            active.iter().find(|(_, dialog, _)| dialog.id == event.id)
        else {
            continue;
        };
        commands
            .entity(entity)
            .try_remove::<(ActiveDialog, FolderPickSpec, FilePickSpec)>();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(error) = &event.error {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
            continue;
        }
        match dialog.kind {
            ActiveDialogKind::Folder => {
                let picked = if event.cancelled {
                    None
                } else {
                    event.paths.first().cloned()
                };
                commands.entity(entity).insert(FolderPickOutcome(picked));
                commands.trigger(OperationCompleted::ok(entity));
            }
            ActiveDialogKind::File => {
                let paths = if event.cancelled {
                    Vec::new()
                } else {
                    event.paths.clone()
                };
                commands.entity(entity).insert(FilePickOutcome(paths));
                commands.trigger(OperationCompleted::ok(entity));
            }
            ActiveDialogKind::Message => {}
        }
    }
}

fn collect_message_outcomes(
    mut completed: MessageReader<AlertDialogCompleted>,
    active: Query<(Entity, &ActiveDialog, &OperationState)>,
    mut commands: Commands,
) {
    for event in completed.read() {
        let Some((entity, dialog, state)) =
            active.iter().find(|(_, dialog, _)| dialog.id == event.id)
        else {
            continue;
        };
        if dialog.kind != ActiveDialogKind::Message {
            continue;
        }
        commands
            .entity(entity)
            .try_remove::<(ActiveDialog, MessageDialogSpec)>();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if let Some(error) = &event.error {
            commands.trigger(OperationCompleted::err(entity, error.to_string()));
            continue;
        }
        let accepted = !event.cancelled && event.button_index == Some(0);
        commands
            .entity(entity)
            .insert(MessageDialogOutcome(accepted));
        commands.trigger(OperationCompleted::ok(entity));
    }
}

fn strip_canceled_outcomes(
    outcomes: Query<
        (Entity, &OperationState),
        Or<(
            Added<FolderPickOutcome>,
            Added<FilePickOutcome>,
            Added<MessageDialogOutcome>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, state) in &outcomes {
        if *state == OperationState::Canceled {
            commands
                .entity(entity)
                .try_remove::<(FolderPickOutcome, FilePickOutcome, MessageDialogOutcome)>();
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::OperationBundle;
    use vmux_test::{TestCorePlugins, TestDriver, TestJobWake};

    use super::*;

    fn test_app() -> App {
        let mut app = App::new();
        app.insert_resource(DialogBackend::Test).add_plugins((
            TestCorePlugins,
            NativeDialogPlugin,
            NativeDialogPlugin,
        ));
        app
    }

    #[test]
    fn duplicate_folder_pick_for_same_owner_is_canceled_while_first_is_active() {
        let mut app = test_app();
        app.world_mut()
            .resource_mut::<DialogTestBackend>()
            .defer_execution = true;
        let owner = app.world_mut().spawn_empty().id();
        let active = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder"),
                OperationTarget::new(owner),
                FolderPickSpec::default().titled("First"),
            ))
            .id();
        app.update();

        let duplicate = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder"),
                OperationTarget::new(owner),
                FolderPickSpec::default().titled("Choose"),
            ))
            .id();
        app.update();

        assert_eq!(
            TestDriver(&mut app).operation_state(active),
            Some(OperationState::Running)
        );
        TestDriver(&mut app).assert_operation(duplicate, OperationState::Canceled);
        assert!(app.world().get::<FolderPickSpec>(duplicate).is_none());
    }

    #[test]
    fn canceling_dialog_operation_cancels_active_dialog() {
        let mut app = test_app();
        app.world_mut()
            .resource_mut::<DialogTestBackend>()
            .defer_execution = true;

        let entity = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message"),
                MessageDialogSpec::new("Confirm", "Proceed?").buttons(DialogButtons::YesNo),
            ))
            .id();
        app.update();
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&DialogOperation>()
                .iter(app.world())
                .count(),
            1
        );

        app.world_mut()
            .entity_mut(entity)
            .insert(OperationState::Canceled);
        app.update();

        assert!(app.world().get::<ActiveDialog>(entity).is_none());
        assert_eq!(
            app.world_mut()
                .query::<&DialogOperation>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn completed_and_failed_dialogs_deliver_outcomes() {
        let mut app = test_app();
        let (wake, wake_rx) = TestJobWake::channel(8);
        app.insert_resource(wake);
        let picked = PathBuf::from("/tmp/example-project");
        {
            let mut backend = app.world_mut().resource_mut::<DialogTestBackend>();
            backend.open_responses.push_back(FileDialogOutcome {
                paths: vec![picked.clone()],
                cancelled: false,
                error: None,
            });
            backend.open_responses.push_back(FileDialogOutcome {
                paths: vec![PathBuf::from("/a")],
                cancelled: false,
                error: None,
            });
            backend.alert_responses.push_back(AlertDialogOutcome {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::Backend("closed".to_string())),
            });
            backend.alert_responses.push_back(AlertDialogOutcome {
                button_index: Some(0),
                cancelled: false,
                error: None,
            });
        }

        let folder_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.folder"),
                FolderPickSpec::default().titled("Folder"),
            ))
            .id();
        let file_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.files"),
                FilePickSpec::default().titled("File").multiple(true),
            ))
            .id();
        let failed_msg_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message.fail"),
                MessageDialogSpec::new("Error", "Fail"),
            ))
            .id();
        let ok_msg_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("dialog.message.ok"),
                MessageDialogSpec::new("Confirm", "Proceed?").buttons(DialogButtons::YesNo),
            ))
            .id();

        app.update();
        assert!(wake_rx.try_recv().is_ok());
        assert!(app.world().get::<MessageDialogSpec>(ok_msg_op).is_some());

        app.update();

        TestDriver(&mut app).assert_operation(folder_op, OperationState::Succeeded);
        TestDriver(&mut app).assert_operation(file_op, OperationState::Succeeded);
        TestDriver(&mut app).assert_operation(failed_msg_op, OperationState::Failed);
        TestDriver(&mut app).assert_operation(ok_msg_op, OperationState::Succeeded);
        assert_eq!(
            app.world().get::<FolderPickOutcome>(folder_op),
            Some(&FolderPickOutcome(Some(picked)))
        );
        assert_eq!(
            app.world().get::<FilePickOutcome>(file_op),
            Some(&FilePickOutcome(vec![PathBuf::from("/a")]))
        );
        assert_eq!(
            app.world().get::<MessageDialogOutcome>(ok_msg_op),
            Some(&MessageDialogOutcome(true))
        );
    }

    #[test]
    fn canceled_dialog_strips_late_result() {
        let mut app = test_app();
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
