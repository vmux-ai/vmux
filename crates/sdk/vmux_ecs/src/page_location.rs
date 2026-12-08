use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Changed, Commands, Entity, On, Query};
use vmux_api::page_location::{PageLocationRequest, PageLocationUiState};
use vmux_api::{BinEvent, PageMetadata, UiEventPermissions};

use crate::UiPlugin;
use crate::ui::{UiEvent, UiPageReady};

pub struct PageLocationPlugin;

impl Plugin for PageLocationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<PageLocationUiState, PageLocationRequest>::default())
            .add_observer(request)
            .add_observer(ready)
            .add_systems(Update, sync);
    }
}

fn request(event: On<UiEvent<PageLocationRequest>>, mut pages: Query<&mut PageMetadata>) {
    let Some(location) = event.payload.location() else {
        return;
    };
    let Ok(mut metadata) = pages.get_mut(event.page) else {
        return;
    };
    let url = location.url(&metadata.url);
    if metadata.url != url {
        metadata.url = url;
    }
}

fn ready(
    event: On<UiPageReady>,
    pages: Query<&PageMetadata>,
    permissions: Query<&UiEventPermissions>,
    mut commands: Commands,
) {
    let Ok(metadata) = pages.get(event.page) else {
        return;
    };
    if !vmux_api::page::UiPermissionCheck::allows_page(
        permissions.iter(),
        &metadata.url,
        PageLocationUiState::PERMISSION,
    ) {
        return;
    }
    commands.trigger(crate::UiStateWrite::<PageLocationUiState>::from_event(
        event.page,
        &PageLocationUiState::from_url(&metadata.url),
    ));
}

type Locations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PageMetadata,
        Option<&'static crate::UiState<PageLocationUiState>>,
    ),
    Changed<PageMetadata>,
>;

fn sync(pages: Locations, permissions: Query<&UiEventPermissions>, mut commands: Commands) {
    for (entity, metadata, state) in &pages {
        if !vmux_api::page::UiPermissionCheck::allows_page(
            permissions.iter(),
            &metadata.url,
            PageLocationUiState::PERMISSION,
        ) {
            continue;
        }
        let location = PageLocationUiState::from_url(&metadata.url);
        if state.and_then(crate::UiState::current) == Some(&location) {
            continue;
        }
        commands.trigger(crate::UiStateWrite::<PageLocationUiState>::from_event(
            entity, &location,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_location_request_updates_only_its_originating_page() {
        let mut app = App::new();
        app.add_plugins(PageLocationPlugin);
        let first = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://settings/?section=general".to_string(),
                ..Default::default()
            })
            .id();
        let second = app
            .world_mut()
            .spawn(PageMetadata {
                url: "git://repository".to_string(),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiEvent {
            page: first,
            payload: PageLocationRequest {
                fragment: "appearance".to_string(),
            },
        });
        assert_eq!(
            app.world().get::<PageMetadata>(first).unwrap().url,
            "vmux://settings/?section=general#appearance"
        );
        assert_eq!(
            app.world().get::<PageMetadata>(second).unwrap().url,
            "git://repository"
        );
        #[cfg(all(host, feature = "headless-host", feature = "product"))]
        assert!(app.world().get::<crate::PageNavigation>(first).is_none());
    }

    #[test]
    fn ready_and_sync_deliver_location_state_for_permitted_pages() {
        let mut app = App::new();
        app.add_plugins(PageLocationPlugin);
        app.world_mut().spawn(UiEventPermissions {
            route: "vmux://settings/".to_string(),
            permissions: vec![PageLocationUiState::PERMISSION.to_string()],
            surfaces: vec!["page".to_string()],
        });
        let page = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://settings/#appearance".to_string(),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiPageReady { page });
        app.world_mut().flush();
        assert_eq!(
            app.world()
                .get::<crate::UiState<PageLocationUiState>>(page)
                .and_then(crate::UiState::current),
            Some(&PageLocationUiState {
                fragment: "appearance".to_string(),
            })
        );

        app.world_mut().get_mut::<PageMetadata>(page).unwrap().url =
            "vmux://settings/#shortcuts".to_string();
        app.update();
        assert_eq!(
            app.world()
                .get::<crate::UiState<PageLocationUiState>>(page)
                .and_then(crate::UiState::current),
            Some(&PageLocationUiState {
                fragment: "shortcuts".to_string(),
            })
        );
    }
}
