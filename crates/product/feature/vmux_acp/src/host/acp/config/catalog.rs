use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{StartSelectMode, StartSelectModel};
use vmux_ecs::{SessionSet, UiEvent};
use vmux_feature::command::{ContributedAgentModels, ContributedAgentModes};

use crate::host::model_selection::{AgentPreferences, Kind, RememberMode, RememberModel};

pub(super) struct CatalogPlugin;

impl bevy_app::prelude::Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(start_select_model)
            .add_observer(start_select_mode)
            .add_systems(
                Update,
                (
                    publish_models.after(SessionSet::ModelSelection),
                    publish_modes.after(SessionSet::ModelSelection),
                ),
            );
    }
}

#[derive(Component)]
struct ModelContribution;

#[derive(Component)]
struct ModeContribution;

fn start_select_model(
    trigger: On<UiEvent<StartSelectModel>>,
    mut remembered: MessageWriter<RememberModel>,
) {
    let request = &trigger.event().payload;
    if request.agent_key.is_empty() || request.model_id.is_empty() {
        return;
    }
    remembered.write(RememberModel {
        agent_id: request.agent_key.clone(),
        model_id: request.model_id.clone(),
    });
}

fn start_select_mode(
    trigger: On<UiEvent<StartSelectMode>>,
    mut remembered: MessageWriter<RememberMode>,
) {
    let request = &trigger.event().payload;
    if request.agent_key.is_empty() || request.mode_id.is_empty() {
        return;
    }
    remembered.write(RememberMode {
        agent_id: request.agent_key.clone(),
        mode_id: request.mode_id.clone(),
    });
}

fn publish_models(
    last_used: AgentPreferences,
    existing: Query<Entity, With<ModelContribution>>,
    mut commands: Commands,
) {
    if !last_used.changed(Kind::Models) {
        return;
    }
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    for catalog in last_used.model_catalogs() {
        commands.spawn((
            Name::new(format!("Agent model catalog {}", catalog.agent_key)),
            ModelContribution,
            ContributedAgentModels(catalog),
        ));
    }
}

fn publish_modes(
    last_used: AgentPreferences,
    existing: Query<Entity, With<ModeContribution>>,
    mut commands: Commands,
) {
    if !last_used.changed(Kind::Modes) {
        return;
    }
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    for catalog in last_used.mode_catalogs() {
        commands.spawn((
            Name::new(format!("Agent mode catalog {}", catalog.agent_key)),
            ModeContribution,
            ContributedAgentModes(catalog),
        ));
    }
}
