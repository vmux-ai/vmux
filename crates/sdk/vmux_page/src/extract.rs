use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::{Changed, Component, Entity, IntoScheduleConfigs, Populated, SystemSet};
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::UiState as UiStateContract;
use vmux_ecs::{UiStateFlushSet, UiStateWriter};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExtractUiStateSet;

pub struct ExtractUiStatePlugin<Source, State>(PhantomData<fn() -> (Source, State)>);

impl<Source, State> Default for ExtractUiStatePlugin<Source, State> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<Source, State> Plugin for ExtractUiStatePlugin<Source, State>
where
    Source: Component,
    State: UiStateContract + PartialEq + Into<State::Update> + for<'a> From<&'a Source>,
{
    fn build(&self, app: &mut App) {
        app.configure_sets(PostUpdate, ExtractUiStateSet.before(UiStateFlushSet))
            .add_systems(
                PostUpdate,
                (extract::<Source, State>, ApplyDeferred)
                    .chain()
                    .in_set(ExtractUiStateSet),
            );
    }
}

fn extract<Source, State>(
    changed: Populated<(Entity, &Source), Changed<Source>>,
    mut writer: UiStateWriter<State>,
) where
    Source: Component,
    State: UiStateContract + PartialEq + Into<State::Update> + for<'a> From<&'a Source>,
{
    for (entity, source) in &changed {
        writer.sync(entity, State::from(source));
    }
}
