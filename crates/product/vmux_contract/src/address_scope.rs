use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Component, Name};
use vmux_api::RoutePattern;

#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct RegisteredAddressScope(pub(crate) RoutePattern<'static>);

pub struct AddressScopePlugin {
    pub scope: &'static str,
}

impl Plugin for AddressScopePlugin {
    fn build(&self, app: &mut App) {
        app.world_mut().spawn((
            Name::new("Address scope"),
            RegisteredAddressScope(RoutePattern::from((self.scope, true))),
        ));
    }

    fn is_unique(&self) -> bool {
        false
    }
}
