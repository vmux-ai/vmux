use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::any_with_component;
use vmux_ecs::page::PageReady;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_flag::{
    ClearLocalFlagOverrideRequest, FlagDefinition, FlagEnvOverrides, FlagIndex, FlagKey, FlagState,
    FlagType, FlagValue, SetLocalFlagOverrideRequest,
};

use super::state::Settings;
use crate::event::{ClearFlagOverrideUiEvent, SetFlagOverrideUiEvent, SettingsFlagsFilterUiEvent};
use crate::state::{FlagRowSnapshot, SettingsFlagsUiState};

pub struct SettingsFlagsPlugin;

impl Plugin for SettingsFlagsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiStatePlugin::<SettingsFlagsUiState>::default(),
            UiIpcEventPlugin::<(
                SetFlagOverrideUiEvent,
                ClearFlagOverrideUiEvent,
                SettingsFlagsFilterUiEvent,
            )>::default(),
        ))
        .add_observer(filter)
        .add_observer(set_override)
        .add_observer(clear_override)
        .add_systems(
            PostUpdate,
            (project, publish)
                .chain()
                .run_if(any_with_component::<Settings>),
        );
    }
}

#[derive(Component, Default)]
pub(super) struct SettingsFlagsProjection(pub(super) SettingsFlagsUiState);

#[derive(Component, Default)]
pub(super) struct SettingsFlagsViewState {
    pub(super) query: String,
}

fn filter(
    trigger: On<UiEvent<SettingsFlagsFilterUiEvent>>,
    mut views: Query<&mut SettingsFlagsViewState, With<Settings>>,
) {
    let Ok(mut view) = views.get_mut(trigger.event().page) else {
        return;
    };
    view.query.clone_from(&trigger.event().payload.query);
}

fn set_override(
    trigger: On<UiEvent<SetFlagOverrideUiEvent>>,
    env: Option<Res<FlagEnvOverrides>>,
    index: Option<Res<FlagIndex>>,
    definitions: Query<&FlagDefinition>,
    requests: Option<ResMut<Messages<SetLocalFlagOverrideRequest>>>,
) {
    let payload = &trigger.event().payload;
    let key = payload.key.trim();
    if key.is_empty() {
        return;
    }
    if env.as_deref().is_some_and(|env| env.0.contains_key(key)) {
        return;
    }
    let Some(index) = index.as_deref() else {
        return;
    };
    let Some(&entity) = index.0.get(key) else {
        return;
    };
    let Ok(definition) = definitions.get(entity) else {
        return;
    };
    let value = FlagValue::from(&payload.value);
    if FlagType::from(&value) != FlagType::from(&definition.default) {
        return;
    }
    let Some(mut requests) = requests else {
        return;
    };
    requests.write(SetLocalFlagOverrideRequest {
        key: FlagKey::from(key),
        value,
    });
}

fn clear_override(
    trigger: On<UiEvent<ClearFlagOverrideUiEvent>>,
    env: Option<Res<FlagEnvOverrides>>,
    index: Option<Res<FlagIndex>>,
    requests: Option<ResMut<Messages<ClearLocalFlagOverrideRequest>>>,
) {
    let key = trigger.event().payload.key.trim();
    if key.is_empty() {
        return;
    }
    if env.as_deref().is_some_and(|env| env.0.contains_key(key)) {
        return;
    }
    let Some(index) = index.as_deref() else {
        return;
    };
    if !index.0.contains_key(key) {
        return;
    }
    let Some(mut requests) = requests else {
        return;
    };
    requests.write(ClearLocalFlagOverrideRequest {
        key: FlagKey::from(key),
    });
}

fn project(
    flags: Query<(&FlagDefinition, &FlagState)>,
    env: Option<Res<FlagEnvOverrides>>,
    mut views: Query<(&SettingsFlagsViewState, &mut SettingsFlagsProjection), With<Settings>>,
) {
    let mut all_rows: Vec<FlagRowSnapshot> = Vec::new();
    for (definition, state) in &flags {
        let locked_by_env = env
            .as_deref()
            .is_some_and(|env| env.0.contains_key(&definition.key.0));
        all_rows.push(FlagRowSnapshot::from((definition, state, locked_by_env)));
    }
    all_rows.sort_by(|left, right| left.key.cmp(&right.key));
    let total_count = all_rows.len() as u32;

    for (view, mut projection) in &mut views {
        let query = view.query.trim().to_ascii_lowercase();
        let rows = if query.is_empty() {
            all_rows.clone()
        } else {
            let mut filtered = Vec::new();
            for row in &all_rows {
                let source_name = match row.source {
                    crate::state::FlagRowSource::Default => "default",
                    crate::state::FlagRowSource::Cloud => "cloud",
                    crate::state::FlagRowSource::Local => "local",
                    crate::state::FlagRowSource::Env => "env",
                };
                if row.key.to_ascii_lowercase().contains(&query)
                    || row.description.to_ascii_lowercase().contains(&query)
                    || row.owner.to_ascii_lowercase().contains(&query)
                    || source_name.contains(&query)
                {
                    filtered.push(row.clone());
                }
            }
            filtered
        };
        let next = SettingsFlagsUiState {
            query: view.query.clone(),
            total_count,
            rows,
        };
        if projection.0 != next {
            projection.0 = next;
        }
    }
}

fn publish(
    views: Populated<(Entity, Ref<PageReady>, Ref<SettingsFlagsProjection>), With<Settings>>,
    mut commands: Commands,
) {
    for (entity, ready, projection) in &views {
        if !ready.is_changed() && !projection.is_changed() {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<SettingsFlagsUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}
