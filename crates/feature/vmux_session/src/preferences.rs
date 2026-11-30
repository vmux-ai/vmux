use bevy_app::{App, Plugin as BevyPlugin, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Active, BaseRevision, Cwd, Description, Order, Revision};

use crate::AgentId;
use crate::driver::preferences::PreferencesIoPlugin as IoPlugin;

use apply::ApplyPlugin;
use state::{Choice, Described, OptionId};
pub(crate) use state::{
    Drain, File, FilePath, Loaded, Preference, Queued, Ready, Root, Selection, SourceUrl,
};
pub use state::{
    Kind, ProfileRequested, RememberMode, RememberModel, RememberModels, RememberModes,
    RetryPreferences,
};

mod apply;
mod catalog;
mod state;
#[cfg(test)]
mod tests;
mod write;

pub struct PreferencesPlugin;

impl BevyPlugin for PreferencesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((IoPlugin, ApplyPlugin))
            .add_message::<ProfileRequested>()
            .add_message::<RememberModel>()
            .add_message::<RememberMode>()
            .add_message::<RememberModels>()
            .add_message::<RememberModes>()
            .add_message::<RetryPreferences>()
            .add_systems(Startup, bind.in_set(ProfileSet))
            .add_systems(
                Update,
                bind.in_set(ProfileSet)
                    .before(crate::driver::preferences::SubmitSet),
            )
            .add_systems(
                Update,
                retry
                    .after(bind)
                    .before(crate::driver::preferences::SubmitSet),
            )
            .add_systems(
                Update,
                (
                    enqueue::<RememberModel, false>,
                    enqueue::<RememberMode, true>,
                    enqueue::<RememberModels, false>,
                    enqueue::<RememberModes, true>,
                    consume,
                )
                    .chain()
                    .in_set(ModelSelectionSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModelSelectionSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProfileSet;

fn bind(
    mut requests: MessageReader<ProfileRequested>,
    roots: Query<(Entity, &Cwd, Has<Active>), With<Root>>,
    mut commands: Commands,
) {
    let Some(request) = requests.read().last() else {
        return;
    };
    let directory = vmux_path::PathIdentity::resolve(&request.0).into_path_buf();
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
            FilePath(directory.join(kind.filename())),
            Revision::default(),
            BaseRevision(0),
            Name::new(kind.filename()),
            ChildOf(root),
        ));
    }
}

#[derive(SystemParam)]
pub struct AgentPreferences<'w, 's> {
    failures: Query<'w, 's, &'static vmux_ecs::OperationError, With<File>>,
    roots: Query<'w, 's, (Entity, Ref<'static, Active>, &'static Cwd), With<Root>>,
    files: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Kind,
            Ref<'static, Revision>,
            Option<Ref<'static, Ready>>,
        ),
        With<File>,
    >,
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static AgentId,
            &'static Selection,
            &'static SourceUrl,
        ),
        With<Preference>,
    >,
    options: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static OptionId,
            &'static Name,
            &'static Description,
            &'static Order,
            Has<Described>,
        ),
        With<Choice>,
    >,
}

impl AgentPreferences<'_, '_> {
    fn root(&self) -> Option<Entity> {
        self.roots.single().ok().map(|(entity, _, _)| entity)
    }

    pub fn profile_matches(&self, directory: &std::path::Path) -> bool {
        self.roots
            .single()
            .is_ok_and(|(_, _, cwd)| cwd.0 == directory)
    }

    pub fn file(&self, kind: Kind) -> Option<Entity> {
        for (entity, parent, candidate, _, _) in &self.files {
            if *candidate == kind && self.root() == Some(parent.parent()) {
                return Some(entity);
            }
        }
        None
    }

    pub fn ready(&self, kind: Kind) -> bool {
        let Some(file) = self.file(kind) else {
            return false;
        };
        self.files
            .get(file)
            .is_ok_and(|(_, _, _, _, ready)| ready.is_some())
    }

    pub fn load_error(&self, kind: Kind) -> Option<(Entity, &str)> {
        if self.ready(kind) {
            return None;
        }
        let file = self.file(kind)?;
        let error = self.failures.get(file).ok()?;
        Some((file, error.message()))
    }

    pub fn changed(&self, kind: Kind) -> bool {
        let Some(file) = self.file(kind) else {
            return false;
        };
        let Ok((_, parent, _, revision, ready)) = self.files.get(file) else {
            return false;
        };
        revision.is_changed()
            || ready.is_some_and(|ready| ready.is_changed())
            || self
                .roots
                .get(parent.parent())
                .is_ok_and(|(_, active, _)| active.is_changed())
    }

    pub fn model(&self, agent: &str) -> Option<&str> {
        self.selected(Kind::Models, agent)
    }

    pub fn mode(&self, agent: &str) -> Option<&str> {
        self.selected(Kind::Modes, agent)
    }

    fn selected(&self, kind: Kind, agent: &str) -> Option<&str> {
        let file = self.file(kind)?;
        if !self.ready(kind) {
            return None;
        }
        for (_, parent, id, selection, _) in &self.entries {
            if parent.parent() == file && id.0 == agent {
                return Some(&selection.0);
            }
        }
        None
    }
}

fn retry(
    mut requests: MessageReader<RetryPreferences>,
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
    mut requests: MessageReader<T>,
    roots: Query<Entity, (With<Root>, With<Active>)>,
    mut files: Query<(Entity, &ChildOf, &Kind, &mut File, Has<Ready>)>,
    mut pending: Query<(Entity, &ChildOf, &mut Order), With<Queued>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let Ok(root) = roots.single() else {
        return;
    };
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
