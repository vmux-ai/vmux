use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::{HostsPage, PageReady, PrewarmedPage};
use crate::channel::wire::{RouteMatch, RouteSpecificity};
use crate::{
    FeatureHydrationPlugin, PageFirstOpened, PageHydration, PageHydrationSet, PageHydrationState,
    PageMetadata, UiPageReady,
};

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct PageHydrationRoute<F: Send + Sync + 'static> {
    routes: Vec<(&'static str, bool)>,
    marker: PhantomData<fn() -> F>,
}

pub struct PageHydrationPlugin<F: Send + Sync + 'static> {
    pub routes: Vec<(&'static str, bool)>,
    pub marker: PhantomData<fn() -> F>,
}

impl<F: Send + Sync + 'static> From<(&'static str, bool)> for PageHydrationPlugin<F> {
    fn from(route: (&'static str, bool)) -> Self {
        Self {
            routes: vec![route],
            marker: PhantomData,
        }
    }
}

impl<F: Send + Sync + 'static> From<&'static [(&'static str, bool)]> for PageHydrationPlugin<F> {
    fn from(routes: &'static [(&'static str, bool)]) -> Self {
        Self {
            routes: routes.to_vec(),
            marker: PhantomData,
        }
    }
}

impl<F: Send + Sync + 'static> Plugin for PageHydrationPlugin<F> {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeatureHydrationPlugin::<F>::default());
        let world = app.world_mut();
        if let Some(entity) = world
            .query_filtered::<Entity, With<PageHydration<F>>>()
            .iter(world)
            .next()
        {
            world.entity_mut(entity).insert(PageHydrationRoute::<F> {
                routes: self.routes.clone(),
                marker: PhantomData,
            });
        }
        app.add_observer(detect_ready_open::<F>)
            .add_systems(Update, detect_open::<F>.in_set(PageHydrationSet::Detect));
    }
}

fn detect_ready_open<F: Send + Sync + 'static>(
    trigger: On<UiPageReady>,
    pages: Query<&PageMetadata, Without<PrewarmedPage>>,
    mut hydration: Single<(&mut PageHydration<F>, &PageHydrationRoute<F>)>,
    mut opened: MessageWriter<PageFirstOpened<F>>,
) {
    let (state, route) = &mut *hydration;
    if state.state != PageHydrationState::Dormant {
        return;
    }
    let page = trigger.event().page;
    let Ok(metadata) = pages.get(page) else {
        return;
    };
    let matched = route.routes.iter().any(|&(pattern_url, owns_subtree)| {
        RouteSpecificity::from(RouteMatch {
            pattern_url,
            owns_subtree,
            candidate: &metadata.url,
        })
        .0
        .is_some()
    });
    if matched {
        state.state = PageHydrationState::Hydrating;
        state.first_page = Some(page);
        opened.write(PageFirstOpened {
            page,
            marker: PhantomData,
        });
    }
}

fn detect_open<F: Send + Sync + 'static>(
    pages: Query<
        (Entity, &PageMetadata),
        (
            Or<(With<HostsPage>, With<PageReady>)>,
            Without<PrewarmedPage>,
        ),
    >,
    mut hydration: Single<(&mut PageHydration<F>, &PageHydrationRoute<F>)>,
    mut opened: MessageWriter<PageFirstOpened<F>>,
) {
    let (state, route) = &mut *hydration;
    if state.state != PageHydrationState::Dormant {
        return;
    }
    for (page, metadata) in &pages {
        let matched = route.routes.iter().any(|&(pattern_url, owns_subtree)| {
            RouteSpecificity::from(RouteMatch {
                pattern_url,
                owns_subtree,
                candidate: &metadata.url,
            })
            .0
            .is_some()
        });
        if matched {
            state.state = PageHydrationState::Hydrating;
            state.first_page = Some(page);
            opened.write(PageFirstOpened {
                page,
                marker: PhantomData,
            });
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PageHydrationCompleted;

    struct DemoSecondaryPage;

    #[test]
    fn page_hydration_ignores_unrelated_and_prewarmed_pages_until_first_real_open() {
        let mut app = App::new();
        app.add_plugins(PageHydrationPlugin::<DemoSecondaryPage>::from((
            "vmux://demo/",
            true,
        )));

        app.world_mut().spawn((
            HostsPage,
            PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
        ));
        let spare = app
            .world_mut()
            .spawn((
                HostsPage,
                PrewarmedPage,
                PageMetadata {
                    url: "vmux://demo/".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&PageHydration<DemoSecondaryPage>>()
                .single(app.world())
                .unwrap()
                .state,
            PageHydrationState::Dormant
        );

        app.world_mut().entity_mut(spare).remove::<PrewarmedPage>();
        app.update();
        let current = *app
            .world_mut()
            .query::<&PageHydration<DemoSecondaryPage>>()
            .single(app.world())
            .unwrap();
        assert_eq!(current.state, PageHydrationState::Hydrating);
        assert_eq!(current.first_page, Some(spare));

        app.world_mut()
            .write_message(PageHydrationCompleted::<DemoSecondaryPage>::default());
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&PageHydration<DemoSecondaryPage>>()
                .single(app.world())
                .unwrap()
                .state,
            PageHydrationState::Active
        );
    }

    #[test]
    fn ui_page_ready_immediately_transitions_dormant_page_to_hydrating() {
        let mut app = App::new();
        app.add_plugins(PageHydrationPlugin::<DemoSecondaryPage>::from((
            "vmux://demo/",
            true,
        )));

        let page = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://demo/panel".into(),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiPageReady { page });
        let current = *app
            .world_mut()
            .query::<&PageHydration<DemoSecondaryPage>>()
            .single(app.world())
            .unwrap();
        assert_eq!(current.state, PageHydrationState::Hydrating);
        assert_eq!(current.first_page, Some(page));
    }
}
