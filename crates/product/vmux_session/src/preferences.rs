use std::path::PathBuf;

use bevy_app::{App, Plugin as BevyPlugin, Startup, Update};
use bevy_ecs::prelude::*;
pub use vmux_contract::session::preferences::{AgentPreferences, ModelSelectionSet, ProfileSet};
use vmux_ecs::{Active, BaseRevision, Cwd, Order, Revision, SessionSet};

use apply::ApplyPlugin;
pub(crate) use codec::Content;
pub(crate) use state::{Drain, File, FilePath, Loaded, Queued, Ready, Root};
pub use state::{
    Kind, ProfileRequested, RememberMode, RememberModel, RememberModels, RememberModes,
    RetryPreferences,
};
use sync::{SubmitSet, SyncPlugin};

mod apply;
pub(crate) mod codec;
pub(crate) mod file;
mod state;
mod sync;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SelectionPhase {
    Enqueue,
    Consume,
}

pub struct PreferencesPlugin;

impl BevyPlugin for PreferencesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((SyncPlugin, ApplyPlugin))
            .configure_sets(Update, ModelSelectionSet.in_set(SessionSet::ModelSelection))
            .configure_sets(
                Update,
                (SelectionPhase::Enqueue, SelectionPhase::Consume)
                    .chain()
                    .in_set(ModelSelectionSet),
            )
            .add_message::<ProfileRequested>()
            .add_message::<RememberModel>()
            .add_message::<RememberMode>()
            .add_message::<RememberModels>()
            .add_message::<RememberModes>()
            .add_message::<RetryPreferences>()
            .add_systems(Startup, bind.in_set(ProfileSet))
            .add_systems(Update, bind.in_set(ProfileSet).before(SubmitSet))
            .add_systems(Update, retry.after(bind).before(SubmitSet))
            .add_systems(
                Update,
                (
                    enqueue::<RememberModel, false>,
                    enqueue::<RememberMode, true>,
                    enqueue::<RememberModels, false>,
                    enqueue::<RememberModes, true>,
                )
                    .chain()
                    .in_set(SelectionPhase::Enqueue),
            )
            .add_systems(Update, consume.in_set(SelectionPhase::Consume));
    }
}

fn bind(
    mut requests: PopulatedMessageReader<ProfileRequested>,
    roots: Query<(Entity, &Cwd, Has<Active>), With<Root>>,
    mut commands: Commands,
) {
    let Some(request) = requests.read().last() else {
        return;
    };
    let directory = PathBuf::from(vmux_path::PathIdentity::resolve(&request.0));
    let mut selected = None;
    for (entity, cwd, active) in &roots {
        if cwd.0 == directory {
            selected = Some(entity);
            if !active {
                commands.entity(entity).insert(Active);
            }
        } else if active {
            commands.entity(entity).remove::<Active>();
        }
    }
    if selected.is_some() {
        return;
    }
    let root = commands
        .spawn((
            Root,
            Cwd(directory.clone()),
            Active,
            Name::new("Agent preferences"),
        ))
        .id();
    for kind in [Kind::Models, Kind::Modes] {
        commands.spawn((
            File {
                pending: None,
                retry_allowed: true,
                next_order: 0,
            },
            kind,
            FilePath(directory.join("session-preferences.ron")),
            Revision::default(),
            BaseRevision(0),
            Name::new(match kind {
                Kind::Models => "Agent models",
                Kind::Modes => "Agent modes",
            }),
            ChildOf(root),
        ));
    }
}

fn retry(
    mut requests: PopulatedMessageReader<RetryPreferences>,
    preferences: AgentPreferences,
    mut files: Query<&mut File>,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for request in requests.read() {
        let Some(file) = preferences.file(request.kind) else {
            continue;
        };
        let Ok(mut state) = files.get_mut(file) else {
            continue;
        };
        state.retry_allowed = true;
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn enqueue<T: Component + Message + Clone, const MODES: bool>(
    mut requests: PopulatedMessageReader<T>,
    If(root): If<Single<Entity, (With<Root>, With<Active>)>>,
    mut files: Query<(Entity, &ChildOf, &Kind, &mut File, Has<Ready>)>,
    mut pending: Query<(Entity, &ChildOf, &mut Order), With<Queued>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let root = *root;
    for request in requests.read() {
        let Some((file_entity, _, _, mut file, ready)) =
            files.iter_mut().find(|(_, parent, kind, _, _)| {
                parent.parent() == root && **kind == if MODES { Kind::Modes } else { Kind::Models }
            })
        else {
            continue;
        };
        if file.next_order == u32::MAX {
            let mut ordered = Vec::new();
            for (entity, parent, order) in &pending {
                if parent.parent() == file_entity {
                    ordered.push((order.0, entity));
                }
            }
            ordered.sort_unstable_by_key(|(order, _)| *order);
            let Ok(next_order) = u32::try_from(ordered.len()) else {
                continue;
            };
            if next_order == u32::MAX {
                continue;
            }
            for (index, (_, entity)) in ordered.into_iter().enumerate() {
                if let Ok((_, _, mut order)) = pending.get_mut(entity) {
                    order.0 = index as u32;
                }
            }
            file.next_order = next_order;
        }
        if !ready {
            file.retry_allowed = true;
        }
        let order = file.next_order;
        file.next_order += 1;
        commands.spawn((
            Queued { consumed: false },
            request.clone(),
            Order(order),
            ChildOf(file_entity),
        ));
        if !ready && let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn consume(preferences: AgentPreferences, mut commands: Commands) {
    for (file, parent, _, _, ready) in &preferences.files {
        if ready.is_some() && preferences.roots.contains(parent.parent()) {
            commands.trigger(Drain { file });
        }
    }
}
