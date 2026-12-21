use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::session::RemoteModelState;

use super::state::{ChatRuntime, ChatUiStateProjection, RepublishChatUiState};
#[cfg(all(test, host))]
use crate::event::SlashCommand;
use crate::event::{ModeState, ModelOptionEntry, ModelState, SlashCommandEntry, SlashCommands};

pub struct ChatModelPlugin;

impl Plugin for ChatModelPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Models>().add_systems(
            Update,
            (
                receive_models.before(ModelProjection),
                project_picker.in_set(ModelProjection),
                emit_picker.after(ModelProjection),
            ),
        );
        #[cfg(host)]
        app.add_observer(publish_state)
            .add_observer(publish_mode_state);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ModelProjection;

#[derive(Component, Message, Clone, Default, PartialEq)]
pub struct Models(pub RemoteModelState);

#[derive(Component, Default)]
pub struct Picker(pub ModelState);

#[derive(Component, Default)]
pub(super) struct ModelPickerProjection(pub ModelState);

pub(super) struct ModelPickerProjectionOps<'a>(pub(super) &'a ModelPickerProjection);

impl ModelPickerProjectionOps<'_> {
    pub(super) fn filtered(&self, query: &str) -> Vec<ModelOptionEntry> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return self.0.0.models.clone();
        }
        let mut matching = Vec::new();
        for model in &self.0.0.models {
            if model.id.to_lowercase().contains(&query)
                || model.name.to_lowercase().contains(&query)
                || model.description.to_lowercase().contains(&query)
            {
                matching.push(model.clone());
            }
        }
        matching
    }
}

#[derive(Component, Default)]
pub(super) struct ModeProjection(pub ModeState);

#[derive(Component, Default)]
pub(super) struct SlashCommandProjection(pub SlashCommands);

pub(super) struct SlashCommandProjectionOps<'a>(pub(super) &'a SlashCommandProjection);

impl SlashCommandProjectionOps<'_> {
    pub(super) fn filtered(&self, query: &str) -> Vec<SlashCommandEntry> {
        let query = query.to_lowercase();
        let mut matching = Vec::new();
        for command in &self.0.0.commands {
            if command.command.name().starts_with(&query) {
                matching.push(command.clone());
            }
        }
        matching
    }
}

#[derive(EntityEvent)]
pub struct ChatModelStateChanged {
    #[event_target]
    webview: Entity,
    state: ModelState,
}

impl ChatModelStateChanged {
    pub fn new(webview: Entity, state: ModelState) -> Self {
        Self { webview, state }
    }
}

#[derive(EntityEvent)]
pub struct ChatModeStateChanged {
    #[event_target]
    webview: Entity,
    state: ModeState,
}

impl ChatModeStateChanged {
    pub fn new(webview: Entity, state: ModeState) -> Self {
        Self { webview, state }
    }
}

type ChangedModelPicker<'w, 's> =
    Query<'w, 's, (&'static Models, &'static mut Picker), (With<ChatRuntime>, Changed<Models>)>;

fn receive_models(
    mut messages: MessageReader<Models>,
    mut runtimes: Query<&mut Models, With<ChatRuntime>>,
) {
    let Ok(mut models) = runtimes.single_mut() else {
        return;
    };
    for update in messages.read() {
        if *models != *update {
            *models = update.clone();
        }
    }
}

fn project_picker(mut runtimes: ChangedModelPicker) {
    let Ok((models, mut picker)) = runtimes.single_mut() else {
        return;
    };
    picker.0 = ModelState {
        current_model_id: models.0.selected_id.clone(),
        models: models.0.models.clone(),
        effort_current: models.0.effort.clone(),
        effort_levels: models.0.effort_levels.clone(),
        ..ModelState::default()
    };
}

fn emit_picker(
    mut refreshes: MessageReader<RepublishChatUiState>,
    mut runtimes: Query<(Ref<Picker>, &mut ChatUiStateProjection), With<ChatRuntime>>,
) {
    let refresh = refreshes.read().count() > 0;
    let Ok((picker, mut projection)) = runtimes.single_mut() else {
        return;
    };
    if refresh || picker.is_changed() {
        super::state::ChatUiStateProjectionMut(&mut projection).write(&picker.0);
    }
}

#[cfg(host)]
fn publish_state(
    trigger: On<ChatModelStateChanged>,
    locale: Option<Res<vmux_command::ResolvedLocale>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    commands
        .entity(event.webview)
        .insert(ModelPickerProjection(event.state.clone()));
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
            event.webview,
            &event.state,
        ),
    );
    let locale = locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(vmux_ui::i18n::Locale::current);
    let commands_list =
        vmux_api::chat::SlashCommand::entries(!event.state.models.is_empty(), |key| {
            locale.translate(key)
        });
    commands
        .entity(event.webview)
        .insert(SlashCommandProjection(SlashCommands {
            commands: commands_list,
        }));
}

#[cfg(host)]
fn publish_mode_state(trigger: On<ChatModeStateChanged>, mut commands: Commands) {
    let event = trigger.event();
    commands
        .entity(event.webview)
        .insert(ModeProjection(event.state.clone()));
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
            event.webview,
            &event.state,
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::UiStateWrite;

    #[derive(Resource, Default)]
    struct Published(Vec<crate::state::ChatUiStatePatch>);

    impl Published {
        fn record(
            trigger: On<UiStateWrite<crate::state::ChatUiState>>,
            mut published: ResMut<Self>,
        ) {
            published
                .0
                .push(vmux_ecs::UiStateWriteOps(trigger.event()).update().clone());
        }
    }

    #[test]
    fn chat_owns_model_and_slash_command_projection() {
        let mut app = App::new();
        app.init_resource::<Published>()
            .add_observer(Published::record)
            .add_observer(publish_state);
        let webview = app.world_mut().spawn_empty().id();

        app.world_mut().trigger(ChatModelStateChanged::new(
            webview,
            ModelState {
                models: vec![crate::event::ModelOptionEntry {
                    id: "model".to_string(),
                    name: "Model".to_string(),
                    description: String::new(),
                }],
                ..ModelState::default()
            },
        ));
        app.world_mut().flush();

        let published = &app.world().resource::<Published>().0;
        assert_eq!(published.len(), 1);
        assert!(published[0].model.is_some());
        let commands = &app
            .world()
            .get::<SlashCommandProjection>(webview)
            .unwrap()
            .0;
        assert_eq!(
            commands
                .commands
                .iter()
                .map(|entry| entry.command)
                .collect::<Vec<_>>(),
            [
                SlashCommand::Upload,
                SlashCommand::Resume,
                SlashCommand::Mcp,
                SlashCommand::Model,
            ]
        );
    }

    #[test]
    fn model_filtering_is_host_owned() {
        let models = ModelPickerProjection(ModelState {
            models: vec![
                ModelOptionEntry {
                    id: "claude-sonnet".into(),
                    name: "Sonnet".into(),
                    description: "Balanced".into(),
                },
                ModelOptionEntry {
                    id: "claude-opus".into(),
                    name: "Opus".into(),
                    description: "Most capable".into(),
                },
            ],
            ..Default::default()
        });

        assert_eq!(
            ModelPickerProjectionOps(&models).filtered("son")[0].id,
            "claude-sonnet"
        );
        assert_eq!(
            ModelPickerProjectionOps(&models).filtered("capable")[0].id,
            "claude-opus"
        );
        assert_eq!(
            ModelPickerProjectionOps(&models).filtered("claude-opus")[0].name,
            "Opus"
        );
    }
}
