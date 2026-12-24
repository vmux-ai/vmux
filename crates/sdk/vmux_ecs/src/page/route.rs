use std::marker::PhantomData;

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::prelude::{Changed, Commands, Component, Entity, On, Query, With, Without};

use crate::PageMetadata;
use crate::ui::UiPageReady;

pub struct PageRoutePlugin<S: Component + Default> {
    matches: fn(&str) -> bool,
    marker: PhantomData<fn() -> S>,
}

impl<S: Component + Default> PageRoutePlugin<S> {
    pub const fn new(matches: fn(&str) -> bool) -> Self {
        Self {
            matches,
            marker: PhantomData,
        }
    }
}

impl<S: Component + Default> Plugin for PageRoutePlugin<S> {
    fn build(&self, app: &mut App) {
        let matches = self.matches;
        app.add_observer(
            move |trigger: On<UiPageReady>,
                  pages: Query<&PageMetadata, Without<S>>,
                  mut commands: Commands| {
                let entity = trigger.event().page;
                if let Ok(page) = pages.get(entity)
                    && matches(&page.url)
                {
                    commands.entity(entity).insert(S::default());
                }
            },
        )
        .add_systems(
            PreUpdate,
            (
                move |pages: Query<
                    (Entity, &PageMetadata),
                    (Without<S>, Changed<PageMetadata>),
                >,
                      mut commands: Commands| {
                    for (entity, page) in &pages {
                        if matches(&page.url) {
                            commands.entity(entity).insert(S::default());
                        }
                    }
                },
                move |pages: Query<(Entity, &PageMetadata), (With<S>, Changed<PageMetadata>)>,
                      mut commands: Commands| {
                    for (entity, page) in &pages {
                        if !matches(&page.url) {
                            commands.entity(entity).remove::<S>();
                        }
                    }
                },
            ),
        );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component, Default, Debug, PartialEq, Eq)]
    struct DemoPageState {
        limit: u32,
    }

    fn demo_plugin() -> PageRoutePlugin<DemoPageState> {
        PageRoutePlugin::new(|url| url.starts_with("vmux://demo/"))
    }

    #[test]
    fn page_route_plugin_attaches_on_match_and_retires_on_navigation() {
        let mut app = App::new();
        app.add_plugins(demo_plugin());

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
        app.add_plugins(demo_plugin());

        let page = app.world_mut().spawn(DemoPageState { limit: 7 }).id();
        app.update();
        assert_eq!(app.world().get::<DemoPageState>(page).unwrap().limit, 7);
    }
}
