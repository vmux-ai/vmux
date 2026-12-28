use std::marker::PhantomData;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;

use super::{About, ForwardEventsSet, MenuPlugin, MenuSet, Selection};

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selected<A: Component + Copy>(pub A);

pub struct MenuActionPlugin<A: Component + Copy> {
    spawn: Option<fn(&mut Commands, Option<About>) -> Entity>,
    about: Option<About>,
    marker: PhantomData<fn() -> A>,
}

impl<A: Component + Copy> Default for MenuActionPlugin<A> {
    fn default() -> Self {
        Self {
            spawn: None,
            about: None,
            marker: PhantomData,
        }
    }
}

impl<A: Component + Copy> MenuActionPlugin<A> {
    pub const fn new(spawn: fn(&mut Commands, Option<About>) -> Entity) -> Self {
        Self {
            spawn: Some(spawn),
            about: None,
            marker: PhantomData,
        }
    }

    pub fn with_about(mut self, about: About) -> Self {
        self.about = Some(about);
        self
    }

    pub fn manual_spawn(mut self) -> Self {
        self.spawn = None;
        self
    }
}

impl<A: Component + Copy> Plugin for MenuActionPlugin<A> {
    fn build(&self, app: &mut App) {
        app.add_message::<Selected<A>>().add_systems(
            Update,
            forward::<A>
                .in_set(MenuSet::Forward)
                .after(ForwardEventsSet),
        );
        if let Some(spawn_fn) = self.spawn {
            if let Some(about) = &self.about {
                app.world_mut()
                    .spawn((ActionAbout::<A>(PhantomData), about.clone()));
            }
            app.add_systems(
                Startup,
                move |mut commands: Commands,
                      abouts: Query<(Entity, &About), With<ActionAbout<A>>>| {
                    let mut about = None;
                    for (entity, metadata) in &abouts {
                        about = Some(metadata.clone());
                        commands.entity(entity).despawn();
                    }
                    spawn_fn(&mut commands, about);
                },
            );
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<MenuPlugin>(),
            "MenuActionPlugin requires MenuPlugin"
        );
    }
}

#[derive(Component)]
struct ActionAbout<A: Component + Copy>(PhantomData<fn() -> A>);

fn forward<A: Component + Copy>(
    mut selections: MessageReader<Selection>,
    actions: Query<&A>,
    mut selected: MessageWriter<Selected<A>>,
) {
    for selection in selections.read() {
        if let Ok(&action) = actions.get(selection.0) {
            selected.write(Selected(action));
        }
    }
}
