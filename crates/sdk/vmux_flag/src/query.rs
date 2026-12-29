use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

use crate::model::{Index, Source, Spec, State, Value};

#[derive(SystemParam)]
pub struct Flags<'w, 's> {
    index: Option<Res<'w, Index>>,
    states: Query<'w, 's, (&'static Spec, &'static State)>,
}

impl Flags<'_, '_> {
    pub fn enabled(&self, key: &str) -> bool {
        self.state(key).is_some_and(|state| state.enabled)
    }

    pub fn value(&self, key: &str) -> Option<&Value> {
        self.state(key).map(|state| &state.value)
    }

    pub fn source(&self, key: &str) -> Option<Source> {
        self.state(key).map(|state| state.source)
    }

    pub fn variant(&self, key: &str) -> Option<&str> {
        self.state(key).and_then(|state| state.variant.as_deref())
    }

    pub fn definition(&self, key: &str) -> Option<&Spec> {
        let entity = self.index.as_ref()?.0.get(key).copied()?;
        self.states
            .get(entity)
            .ok()
            .map(|(definition, _)| definition)
    }

    pub fn state(&self, key: &str) -> Option<&State> {
        let entity = self.index.as_ref()?.0.get(key).copied()?;
        self.states.get(entity).ok().map(|(_, state)| state)
    }

    pub fn when_enabled(key: &'static str) -> impl Fn(Flags) -> bool + Clone {
        move |flags: Flags| flags.enabled(key)
    }
}
