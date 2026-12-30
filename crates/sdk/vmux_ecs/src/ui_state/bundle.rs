use std::marker::PhantomData;

use crate::channel::wire::{UiEventSet, UiStateSet};
use bevy_app::{App, Plugin};

use super::UiStatePlugin;
use crate::ui::UiIpcEventPlugin;

#[crate::phantom_default]
pub struct UiPlugin<S = (), E = ()> {
    post_update: bool,
    marker: PhantomData<fn() -> (S, E)>,
}

impl UiPlugin<(), ()> {
    pub fn state<S: UiStateSet>() -> UiPlugin<S, ()> {
        UiPlugin::default()
    }

    pub fn events<E: UiEventSet>() -> UiPlugin<(), E> {
        UiPlugin::default()
    }
}

impl<S, E> UiPlugin<S, E> {
    pub fn with_post_update_flush() -> Self {
        Self {
            post_update: true,
            marker: PhantomData,
        }
    }
}

impl<S: UiStateSet, E: UiEventSet> Plugin for UiPlugin<S, E> {
    fn build(&self, app: &mut App) {
        if self.post_update {
            app.add_plugins(UiStatePlugin::<S>::with_post_update_flush());
        } else {
            app.add_plugins(UiStatePlugin::<S>::default());
        }
        app.add_plugins(UiIpcEventPlugin::<E>::default());
    }

    fn is_unique(&self) -> bool {
        false
    }
}
