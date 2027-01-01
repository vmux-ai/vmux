use std::any::type_name;
use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[crate::system_set]
pub enum PageHydrationSet {
    Detect,
    Hydrate,
    Complete,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageHydrationState {
    #[default]
    Dormant,
    Hydrating,
    Active,
}

#[derive(Component)]
#[crate::phantom_default(clone, copy)]
pub struct PageHydration<F: Send + Sync + 'static> {
    pub state: PageHydrationState,
    pub first_page: Option<Entity>,
    pub marker: PhantomData<fn() -> F>,
}

impl<F: Send + Sync + 'static> PartialEq for PageHydration<F> {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state && self.first_page == other.first_page
    }
}

impl<F: Send + Sync + 'static> Eq for PageHydration<F> {}

impl<F: Send + Sync + 'static> fmt::Debug for PageHydration<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PageHydration")
            .field("state", &self.state)
            .field("first_page", &self.first_page)
            .finish()
    }
}

#[derive(Message)]
pub struct PageFirstOpened<F: Send + Sync + 'static> {
    pub page: Entity,
    pub marker: PhantomData<fn() -> F>,
}

impl<F: Send + Sync + 'static> Clone for PageFirstOpened<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: Send + Sync + 'static> Copy for PageFirstOpened<F> {}

impl<F: Send + Sync + 'static> PartialEq for PageFirstOpened<F> {
    fn eq(&self, other: &Self) -> bool {
        self.page == other.page
    }
}

impl<F: Send + Sync + 'static> Eq for PageFirstOpened<F> {}

impl<F: Send + Sync + 'static> fmt::Debug for PageFirstOpened<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PageFirstOpened")
            .field("page", &self.page)
            .finish()
    }
}

#[derive(Message)]
#[crate::phantom_default(clone, copy)]
pub struct PageHydrationRequest<F: Send + Sync + 'static> {
    pub page: Option<Entity>,
    pub marker: PhantomData<fn() -> F>,
}

impl<F: Send + Sync + 'static> PartialEq for PageHydrationRequest<F> {
    fn eq(&self, other: &Self) -> bool {
        self.page == other.page
    }
}

impl<F: Send + Sync + 'static> Eq for PageHydrationRequest<F> {}

impl<F: Send + Sync + 'static> fmt::Debug for PageHydrationRequest<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PageHydrationRequest")
            .field("page", &self.page)
            .finish()
    }
}

#[derive(Message)]
#[crate::phantom_default(clone, copy)]
pub struct PageHydrationCompleted<F: Send + Sync + 'static> {
    pub marker: PhantomData<fn() -> F>,
}

impl<F: Send + Sync + 'static> PartialEq for PageHydrationCompleted<F> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<F: Send + Sync + 'static> Eq for PageHydrationCompleted<F> {}

impl<F: Send + Sync + 'static> fmt::Debug for PageHydrationCompleted<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PageHydrationCompleted")
    }
}

#[crate::phantom_default]
pub struct FeatureHydrationPlugin<F: Send + Sync + 'static>(pub PhantomData<fn() -> F>);

#[derive(Resource)]
struct FeatureHydrationInstalled<F: Send + Sync + 'static>(PhantomData<fn() -> F>);

impl<F: Send + Sync + 'static> Plugin for FeatureHydrationPlugin<F> {
    fn build(&self, app: &mut App) {
        if app
            .world()
            .contains_resource::<FeatureHydrationInstalled<F>>()
        {
            return;
        }
        app.insert_resource(FeatureHydrationInstalled::<F>(PhantomData));
        let world = app.world_mut();
        if world
            .query::<&PageHydration<F>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new(format!("Page hydration {}", type_name::<F>())),
                PageHydration::<F>::default(),
            ));
        }
        app.add_message::<PageFirstOpened<F>>()
            .add_message::<PageHydrationRequest<F>>()
            .add_message::<PageHydrationCompleted<F>>()
            .configure_sets(
                Update,
                (
                    PageHydrationSet::Detect,
                    PageHydrationSet::Hydrate,
                    PageHydrationSet::Complete,
                )
                    .chain(),
            )
            .add_systems(Update, accept_request::<F>.in_set(PageHydrationSet::Detect))
            .add_systems(Update, finish::<F>.in_set(PageHydrationSet::Complete));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn accept_request<F: Send + Sync + 'static>(
    mut requests: PopulatedMessageReader<PageHydrationRequest<F>>,
    mut hydration: Single<&mut PageHydration<F>>,
    mut opened: MessageWriter<PageFirstOpened<F>>,
) {
    for request in requests.read() {
        if hydration.state != PageHydrationState::Dormant {
            continue;
        }
        hydration.state = PageHydrationState::Hydrating;
        hydration.first_page = request.page;
        if let Some(page) = request.page {
            opened.write(PageFirstOpened {
                page,
                marker: PhantomData,
            });
        }
    }
}

fn finish<F: Send + Sync + 'static>(
    mut completed: PopulatedMessageReader<PageHydrationCompleted<F>>,
    mut hydration: Single<&mut PageHydration<F>>,
) {
    for _ in completed.read() {
        if hydration.state == PageHydrationState::Hydrating {
            hydration.state = PageHydrationState::Active;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DemoFeature;

    #[derive(Resource, Default)]
    struct OpenedLog(Vec<Entity>);

    fn record_opened(
        mut events: PopulatedMessageReader<PageFirstOpened<DemoFeature>>,
        mut log: ResMut<OpenedLog>,
    ) {
        for event in events.read() {
            log.0.push(event.page);
        }
    }

    #[test]
    fn feature_hydration_starts_dormant_and_transitions_once() {
        let mut app = App::new();
        app.add_plugins(FeatureHydrationPlugin::<DemoFeature>::default())
            .init_resource::<OpenedLog>()
            .add_systems(Update, record_opened.in_set(PageHydrationSet::Hydrate));

        app.update();
        let initial = *app
            .world_mut()
            .query::<&PageHydration<DemoFeature>>()
            .single(app.world())
            .unwrap();
        assert_eq!(initial.state, PageHydrationState::Dormant);
        assert_eq!(initial.first_page, None);
        assert!(app.world().resource::<OpenedLog>().0.is_empty());

        let first = app.world_mut().spawn_empty().id();
        let second = app.world_mut().spawn_empty().id();
        app.world_mut()
            .write_message(PageHydrationRequest::<DemoFeature> {
                page: Some(first),
                marker: PhantomData,
            });
        app.update();
        let hydrating = *app
            .world_mut()
            .query::<&PageHydration<DemoFeature>>()
            .single(app.world())
            .unwrap();
        assert_eq!(hydrating.state, PageHydrationState::Hydrating);
        assert_eq!(hydrating.first_page, Some(first));
        assert_eq!(app.world().resource::<OpenedLog>().0, vec![first]);

        app.world_mut()
            .write_message(PageHydrationRequest::<DemoFeature> {
                page: Some(second),
                marker: PhantomData,
            });
        app.world_mut()
            .write_message(PageHydrationCompleted::<DemoFeature>::default());
        app.update();
        let active = *app
            .world_mut()
            .query::<&PageHydration<DemoFeature>>()
            .single(app.world())
            .unwrap();
        assert_eq!(active.state, PageHydrationState::Active);
        assert_eq!(active.first_page, Some(first));
        assert_eq!(app.world().resource::<OpenedLog>().0, vec![first]);
    }
}
