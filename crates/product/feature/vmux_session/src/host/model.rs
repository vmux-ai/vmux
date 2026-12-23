use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::session::RemoteModelState;

use super::state::{ChatRuntime, ChatUiStateProjection, RepublishChatUiState};
#[cfg(all(test, host))]
use crate::event::SlashCommand;
use crate::event::{ModeState, ModelState, SlashCommands};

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

#[derive(Component, Default)]
pub(super) struct ModeProjection(pub ModeState);

#[derive(Component, Default)]
pub(super) struct SlashCommandProjection(pub SlashCommands);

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
        projection.patches.push(picker.0.clone().into());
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
            published.0.push(trigger.event().update.clone());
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

    #[cfg(host)]
    #[test]
    fn model_filtering_is_host_owned() {
        let mut app = App::new();
        app.add_plugins(super::super::key::ChatKeyPlugin);
        let page = app
            .world_mut()
            .spawn((
                super::super::session::SessionView,
                ModelPickerProjection(ModelState {
                    models: vec![
                        crate::event::ModelOptionEntry {
                            id: "claude-sonnet".into(),
                            name: "Sonnet".into(),
                            description: "Balanced".into(),
                        },
                        crate::event::ModelOptionEntry {
                            id: "claude-opus".into(),
                            name: "Opus".into(),
                            description: "Most capable".into(),
                        },
                    ],
                    ..Default::default()
                }),
            ))
            .id();

        for (draft, expected_id, expected_name) in [
            ("/model son", "claude-sonnet", "Sonnet"),
            ("/model capable", "claude-opus", "Opus"),
            ("/model claude-opus", "claude-opus", "Opus"),
        ] {
            app.world_mut()
                .get_mut::<super::super::composer::ComposerState>(page)
                .unwrap()
                .draft = draft.into();
            app.update();
            let selector = &app
                .world()
                .get::<super::super::key::ChatSelectorProjection>(page)
                .unwrap()
                .0;
            assert_eq!(selector.models[0].id, expected_id);
            assert_eq!(selector.models[0].name, expected_name);
        }
    }
}
