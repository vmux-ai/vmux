use std::marker::PhantomData;

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::prelude::{Changed, Commands, Component, Entity, On, Query, With, Without};

use crate::PageMetadata;
use crate::ui::UiPageReady;

pub trait PageRoute: Component + Default + Send + Sync + 'static {
    fn matches(url: &str) -> bool;
}

#[crate::phantom_default]
pub struct PageRoutePlugin<S: PageRoute>(PhantomData<fn() -> S>);

impl<S: PageRoute> Plugin for PageRoutePlugin<S> {
    fn build(&self, app: &mut App) {
        app.add_observer(attach_on_ready::<S>)
            .add_systems(PreUpdate, (attach_on_route::<S>, retire::<S>));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn attach_on_ready<S: PageRoute>(
    trigger: On<UiPageReady>,
    pages: Query<&PageMetadata, Without<S>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if let Ok(page) = pages.get(entity)
        && S::matches(&page.url)
    {
        commands.entity(entity).insert(S::default());
    }
}

type RouteAttachPages<'w, 's, S> =
    Query<'w, 's, (Entity, &'static PageMetadata), (Without<S>, Changed<PageMetadata>)>;

type RouteRetirePages<'w, 's, S> =
    Query<'w, 's, (Entity, &'static PageMetadata), (With<S>, Changed<PageMetadata>)>;

fn attach_on_route<S: PageRoute>(pages: RouteAttachPages<S>, mut commands: Commands) {
    for (entity, page) in &pages {
        if S::matches(&page.url) {
            commands.entity(entity).insert(S::default());
        }
    }
}

fn retire<S: PageRoute>(pages: RouteRetirePages<S>, mut commands: Commands) {
    for (entity, page) in &pages {
        if !S::matches(&page.url) {
            commands.entity(entity).remove::<S>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Default, Debug, PartialEq, Eq)]
    struct DemoPageState {
        limit: u32,
    }

    impl PageRoute for DemoPageState {
        fn matches(url: &str) -> bool {
            url.starts_with("vmux://demo/")
        }
    }

    #[test]
    fn page_route_plugin_attaches_on_match_and_retires_on_navigation() {
        let mut app = App::new();
        app.add_plugins(PageRoutePlugin::<DemoPageState>::default());

        let page = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://demo/list".into(),
                ..Default::default()
            })
            .id();
        app.update();
        assert_eq!(
            app.world().get::<DemoPageState>(page),
            Some(&DemoPageState::default())
        );

        app.world_mut()
            .entity_mut(page)
            .get_mut::<DemoPageState>()
            .unwrap()
            .limit = 42;
        app.world_mut()
            .entity_mut(page)
            .get_mut::<PageMetadata>()
            .unwrap()
            .url = "vmux://demo/detail".into();
        app.update();
        assert_eq!(app.world().get::<DemoPageState>(page).unwrap().limit, 42);

        app.world_mut()
            .entity_mut(page)
            .get_mut::<PageMetadata>()
            .unwrap()
            .url = "vmux://settings/".into();
        app.update();
        assert!(app.world().get::<DemoPageState>(page).is_none());
    }

    #[test]
    fn page_route_plugin_preserves_state_without_page_metadata() {
        let mut app = App::new();
        app.add_plugins(PageRoutePlugin::<DemoPageState>::default());

        let page = app.world_mut().spawn(DemoPageState { limit: 7 }).id();
        app.update();
        assert_eq!(app.world().get::<DemoPageState>(page).unwrap().limit, 7);
    }
}
