use std::marker::PhantomData;

use bevy_app::{App, Plugin};

use crate::autosave::AutoSavePlugin;
use crate::schema::{Schema, SchemaPlugin};

#[vmux_macro::phantom_default]
pub struct StorePlugin<S: Schema>(PhantomData<fn() -> S>);

impl<S: Schema> Plugin for StorePlugin<S> {
    fn build(&self, app: &mut App) {
        app.add_plugins((SchemaPlugin::<S>::default(), AutoSavePlugin::<S>::default()));
    }
}
