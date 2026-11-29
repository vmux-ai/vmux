use std::marker::PhantomData;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;

use super::{About, MenuPlugin, MenuSet, Selection, forward_events};

pub trait MenuAction: Component + Copy + Send + Sync + 'static {
    fn id(self) -> &'static str;

    fn spawn(commands: &mut Commands, about: Option<About>) -> Entity;
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selected<A: MenuAction>(pub A);

pub struct MenuActionPlugin<A: MenuAction> {
    auto_spawn: bool,
    about: Option<About>,
    marker: PhantomData<fn() -> A>,
}

impl<A: MenuAction> Default for MenuActionPlugin<A> {
    fn default() -> Self {
        Self {
            auto_spawn: true,
            about: None,
            marker: PhantomData,
        }
    }
}

impl<A: MenuAction> MenuActionPlugin<A> {
    pub fn with_about(mut self, about: About) -> Self {
        self.about = Some(about);
        self
    }

    pub fn manual_spawn(mut self) -> Self {
        self.auto_spawn = false;
        self
    }
}

impl<A: MenuAction> Plugin for MenuActionPlugin<A> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MenuPlugin>() {
            app.add_plugins(MenuPlugin);
        }
        app.add_message::<Selected<A>>().add_systems(
            Update,
            forward_actions::<A>
                .in_set(MenuSet::Forward)
                .after(forward_events),
        );
        if self.auto_spawn {
            if let Some(about) = &self.about {
                app.world_mut()
                    .spawn((ActionAbout::<A>::default(), about.clone()));
            }
            app.add_systems(Startup, spawn_actions::<A>);
        }
    }
}

#[derive(Component)]
struct ActionAbout<A: MenuAction>(PhantomData<fn() -> A>);

impl<A: MenuAction> Default for ActionAbout<A> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

fn spawn_actions<A: MenuAction>(
    mut commands: Commands,
    abouts: Query<(Entity, &About), With<ActionAbout<A>>>,
) {
    let mut about = None;
    for (entity, metadata) in &abouts {
        about = Some(metadata.clone());
        commands.entity(entity).despawn();
    }
    A::spawn(&mut commands, about);
}

fn forward_actions<A: MenuAction>(
    mut selections: MessageReader<Selection>,
    actions: Query<&A>,
    mut selected: MessageWriter<Selected<A>>,
) {
    for selection in selections.read() {
        if let Ok(&action) = actions.get(selection.target()) {
            selected.write(Selected(action));
        }
    }
}
