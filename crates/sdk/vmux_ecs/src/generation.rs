use std::any::TypeId;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;

use crate::{Operation, OperationState, OperationTarget};

#[vmux_ecs::phantom_default]
pub struct GenerationPlugin<Tag: Send + Sync + 'static = ()>(PhantomData<fn() -> Tag>);

impl<Tag: Send + Sync + 'static> Plugin for GenerationPlugin<Tag> {
    fn build(&self, app: &mut App) {
        let set = GenerationSet::of::<Tag>();
        app.add_systems(Update, (guard::<Tag>, ApplyDeferred).chain().in_set(set))
            .add_systems(
                PostUpdate,
                (guard::<Tag>, ApplyDeferred).chain().in_set(set),
            );
    }
}

#[vmux_ecs::system_set(typed)]
pub struct GenerationSet(TypeId);

#[derive(Component)]
pub struct SequenceCounter<Tag: Send + Sync + 'static = ()> {
    pub next: u64,
    marker: PhantomData<fn() -> Tag>,
}

impl<Tag: Send + Sync + 'static> Default for SequenceCounter<Tag> {
    fn default() -> Self {
        Self::from(0)
    }
}

impl<Tag: Send + Sync + 'static> From<u64> for SequenceCounter<Tag> {
    fn from(next: u64) -> Self {
        Self {
            next,
            marker: PhantomData,
        }
    }
}

impl<Tag: Send + Sync + 'static> fmt::Debug for SequenceCounter<Tag> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("SequenceCounter")
            .field(&self.next)
            .finish()
    }
}

#[derive(Resource)]
pub struct GlobalSequence<Tag: Send + Sync + 'static = ()> {
    pub next: u64,
    marker: PhantomData<fn() -> Tag>,
}

impl<Tag: Send + Sync + 'static> Default for GlobalSequence<Tag> {
    fn default() -> Self {
        Self::from(0)
    }
}

impl<Tag: Send + Sync + 'static> From<u64> for GlobalSequence<Tag> {
    fn from(next: u64) -> Self {
        Self {
            next,
            marker: PhantomData,
        }
    }
}

impl<Tag: Send + Sync + 'static> fmt::Debug for GlobalSequence<Tag> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("GlobalSequence")
            .field(&self.next)
            .finish()
    }
}

#[derive(Component)]
pub struct Generation<Tag: Send + Sync + 'static = ()> {
    pub value: u64,
    marker: PhantomData<fn() -> Tag>,
}

impl<Tag: Send + Sync + 'static> From<u64> for Generation<Tag> {
    fn from(value: u64) -> Self {
        Self {
            value,
            marker: PhantomData,
        }
    }
}

impl<Tag: Send + Sync + 'static> Default for Generation<Tag> {
    fn default() -> Self {
        Self::from(0)
    }
}

impl<Tag: Send + Sync + 'static> Clone for Generation<Tag> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Tag: Send + Sync + 'static> Copy for Generation<Tag> {}

impl<Tag: Send + Sync + 'static> PartialEq for Generation<Tag> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<Tag: Send + Sync + 'static> Eq for Generation<Tag> {}

impl<Tag: Send + Sync + 'static> PartialOrd for Generation<Tag> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<Tag: Send + Sync + 'static> Ord for Generation<Tag> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.value.cmp(&other.value)
    }
}

impl<Tag: Send + Sync + 'static> Hash for Generation<Tag> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<Tag: Send + Sync + 'static> fmt::Debug for Generation<Tag> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("Generation")
            .field(&self.value)
            .finish()
    }
}

#[derive(Component)]
#[component(immutable)]
pub struct AtGeneration<Tag: Send + Sync + 'static = ()> {
    pub value: u64,
    marker: PhantomData<fn() -> Tag>,
}

impl<Tag: Send + Sync + 'static> From<u64> for AtGeneration<Tag> {
    fn from(value: u64) -> Self {
        Self {
            value,
            marker: PhantomData,
        }
    }
}

impl<Tag: Send + Sync + 'static> From<Generation<Tag>> for AtGeneration<Tag> {
    fn from(generation: Generation<Tag>) -> Self {
        Self {
            value: generation.value,
            marker: PhantomData,
        }
    }
}

impl<Tag: Send + Sync + 'static> Clone for AtGeneration<Tag> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Tag: Send + Sync + 'static> Copy for AtGeneration<Tag> {}

impl<Tag: Send + Sync + 'static> PartialEq for AtGeneration<Tag> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<Tag: Send + Sync + 'static> Eq for AtGeneration<Tag> {}

impl<Tag: Send + Sync + 'static> PartialOrd for AtGeneration<Tag> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<Tag: Send + Sync + 'static> Ord for AtGeneration<Tag> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.value.cmp(&other.value)
    }
}

impl<Tag: Send + Sync + 'static> Hash for AtGeneration<Tag> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<Tag: Send + Sync + 'static> fmt::Debug for AtGeneration<Tag> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("AtGeneration")
            .field(&self.value)
            .finish()
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Stale<Tag: Send + Sync + 'static = ()>(PhantomData<fn() -> Tag>);

impl<Tag: Send + Sync + 'static> Default for Stale<Tag> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<Tag: Send + Sync + 'static> Clone for Stale<Tag> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Tag: Send + Sync + 'static> Copy for Stale<Tag> {}

impl<Tag: Send + Sync + 'static> PartialEq for Stale<Tag> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<Tag: Send + Sync + 'static> Eq for Stale<Tag> {}

impl<Tag: Send + Sync + 'static> Hash for Stale<Tag> {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

impl<Tag: Send + Sync + 'static> fmt::Debug for Stale<Tag> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Stale")
    }
}

fn guard<Tag: Send + Sync + 'static>(
    owners: Query<&Generation<Tag>>,
    changed_owners: Query<(), Changed<Generation<Tag>>>,
    changed_work: Query<
        (),
        (
            With<AtGeneration<Tag>>,
            Without<Stale<Tag>>,
            Or<(
                Added<AtGeneration<Tag>>,
                Changed<ChildOf>,
                Changed<OperationTarget>,
            )>,
        ),
    >,
    mut work: Query<
        (
            Entity,
            &AtGeneration<Tag>,
            Option<&ChildOf>,
            Option<&OperationTarget>,
            Option<&mut OperationState>,
            Has<Operation>,
        ),
        Without<Stale<Tag>>,
    >,
    mut commands: Commands,
) {
    if changed_owners.is_empty() && changed_work.is_empty() {
        return;
    }
    for (entity, at, parent, target, state, is_operation) in &mut work {
        let mut stale = false;
        if let Some(target) = target
            && let Ok(current) = owners.get(target.entity())
            && at.value != current.value
        {
            stale = true;
        }
        if !stale
            && let Some(parent) = parent
            && let Ok(current) = owners.get(parent.parent())
            && at.value != current.value
        {
            stale = true;
        }
        if !stale {
            continue;
        }
        commands.entity(entity).try_insert(Stale::<Tag>::default());
        if is_operation
            && let Some(mut state) = state
            && matches!(*state, OperationState::Pending | OperationState::Running)
        {
            *state = OperationState::Canceled;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OperationBundle;

    struct DocumentTag;
    struct OtherTag;

    #[test]
    fn sequence_counters_advance_monotonically_without_wrapping_backward() {
        let mut counter = SequenceCounter::<DocumentTag>::default();
        assert_eq!(counter.next, 0);
        assert_eq!(
            {
                let c = &mut counter;
                let value = c.next;
                c.next = c.next.saturating_add(1);
                value
            },
            0
        );
        assert_eq!(
            {
                let c = &mut counter;
                let value = c.next;
                c.next = c.next.saturating_add(1);
                value
            },
            1
        );
        assert_eq!(counter.next, 2);

        let mut custom = SequenceCounter::<DocumentTag>::from(10);
        assert_eq!(
            {
                let c = &mut custom;
                let value = c.next;
                c.next = c.next.saturating_add(1);
                value
            },
            10
        );
        assert_eq!(
            {
                let c = &mut custom;
                let value = c.next;
                c.next = c.next.saturating_add(1);
                value
            },
            11
        );

        let mut global = GlobalSequence::<DocumentTag>::from(u64::MAX);
        let first = global.next;
        global.next = global.next.saturating_add(1);
        let second = global.next;
        assert_eq!((first, second), (u64::MAX, u64::MAX));
    }

    #[test]
    fn advancing_generation_marks_stale_and_cancels_in_flight_child_and_targeted_operations() {
        let mut app = App::new();
        app.add_plugins((
            GenerationPlugin::<DocumentTag>::default(),
            GenerationPlugin::<OtherTag>::default(),
        ));

        let owner = app
            .world_mut()
            .spawn((
                Generation::<DocumentTag>::from(1),
                Generation::<OtherTag>::from(1),
            ))
            .id();
        let child_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("doc.child").running(),
                ChildOf(owner),
                AtGeneration::<DocumentTag>::from(1),
            ))
            .id();
        let targeted_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("doc.targeted"),
                OperationTarget::new(owner),
                AtGeneration::<DocumentTag>::from(1),
            ))
            .id();
        let finished_op = app
            .world_mut()
            .spawn((
                Operation,
                OperationState::Succeeded,
                OperationTarget::new(owner),
                AtGeneration::<DocumentTag>::from(1),
            ))
            .id();
        let plain_work = app
            .world_mut()
            .spawn((
                OperationTarget::new(owner),
                AtGeneration::<DocumentTag>::from(1),
            ))
            .id();
        let other_tag_op = app
            .world_mut()
            .spawn((
                OperationBundle::named("other.op").running(),
                ChildOf(owner),
                AtGeneration::<OtherTag>::from(1),
            ))
            .id();

        app.update();
        assert!(app.world().get::<Stale<DocumentTag>>(child_op).is_none());
        assert_eq!(
            app.world().get::<OperationState>(child_op),
            Some(&OperationState::Running)
        );
        assert_eq!(
            app.world().get::<OperationState>(targeted_op),
            Some(&OperationState::Pending)
        );

        let next = {
            let mut g = app
                .world_mut()
                .get_mut::<Generation<DocumentTag>>(owner)
                .unwrap();
            g.value = g.value.saturating_add(1);
            g.value
        };
        assert_eq!(next, 2);

        app.update();

        assert!(app.world().get::<Stale<DocumentTag>>(child_op).is_some());
        assert_eq!(
            app.world().get::<OperationState>(child_op),
            Some(&OperationState::Canceled)
        );
        assert!(app.world().get::<Stale<DocumentTag>>(targeted_op).is_some());
        assert_eq!(
            app.world().get::<OperationState>(targeted_op),
            Some(&OperationState::Canceled)
        );
        assert!(app.world().get::<Stale<DocumentTag>>(finished_op).is_some());
        assert_eq!(
            app.world().get::<OperationState>(finished_op),
            Some(&OperationState::Succeeded)
        );
        assert!(app.world().get::<Stale<DocumentTag>>(plain_work).is_some());
        assert!(app.world().get::<Stale<OtherTag>>(other_tag_op).is_none());
        assert_eq!(
            app.world().get::<OperationState>(other_tag_op),
            Some(&OperationState::Running)
        );
    }

    #[test]
    fn late_work_spawned_at_an_older_generation_is_immediately_marked_stale_and_canceled() {
        let mut app = App::new();
        app.add_plugins(GenerationPlugin::<DocumentTag>::default());

        let owner = app
            .world_mut()
            .spawn(Generation::<DocumentTag>::from(5))
            .id();
        app.update();

        let late = app
            .world_mut()
            .spawn((
                OperationBundle::named("doc.late").running(),
                OperationTarget::new(owner),
                AtGeneration::<DocumentTag>::from(4),
            ))
            .id();

        app.update();

        assert!(app.world().get::<Stale<DocumentTag>>(late).is_some());
        assert_eq!(
            app.world().get::<OperationState>(late),
            Some(&OperationState::Canceled)
        );
    }
}
