use crate::channel::wire::{
    BinEvent, PageLocationRequest, PageLocationUiState, PageLocationUrl, PageMetadata,
    UiEventPermissions, UiPermissionAllowed,
};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Changed, Commands, Entity, On, Query};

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
    let Ok(location) = PageLocationUiState::try_from(&event.payload) else {
        return;
    };
    let Ok(mut metadata) = pages.get_mut(event.page) else {
        return;
    };
    let url = PageLocationUrl::from((&location, metadata.url.as_str())).0;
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
    if !UiPermissionAllowed::from((
        permissions.iter(),
        metadata.url.as_str(),
        PageLocationUiState::PERMISSION,
    ))
    .0
    {
        return;
    }
    commands.trigger(crate::UiStateWrite::<PageLocationUiState>::from_event(
        event.page,
        &PageLocationUiState::from(metadata.url.as_str()),
    ));
}

fn sync(
    pages: Query<
        (
            Entity,
            &PageMetadata,
            Option<&crate::UiState<PageLocationUiState>>,
        ),
        Changed<PageMetadata>,
    >,
    permissions: Query<&UiEventPermissions>,
    mut commands: Commands,
) {
    for (entity, metadata, state) in &pages {
        if !UiPermissionAllowed::from((
            permissions.iter(),
            metadata.url.as_str(),
            PageLocationUiState::PERMISSION,
        ))
        .0
        {
            continue;
        }
        let location = PageLocationUiState::from(metadata.url.as_str());
        if state.and_then(|state| state.retained.as_ref()) == Some(&location) {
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
        #[cfg(all(host, feature = "headless-host"))]
        assert!(app.world().get::<crate::PageTransition>(first).is_none());
    }

    #[test]
    fn ready_and_sync_deliver_location_state_for_permitted_pages() {
        let mut app = App::new();
        app.add_plugins(PageLocationPlugin)
            .add_observer(|trigger: On<crate::ui::UiEmitEvent>| {
                trigger.event().receipt.mark_delivered();
            });
        app.world_mut().spawn(UiEventPermissions {
            url: "vmux://settings/",
            owns_subtree: true,
            permissions: &[PageLocationUiState::PERMISSION],
        });
        let page = app
            .world_mut()
            .spawn((
                crate::ui::UiIpcGeneration(1),
                crate::ui::UiIpcNavigationRevision(1),
                crate::ui::UiIpcEpoch(1),
                crate::ui::UiIpcReady,
                PageMetadata {
                    url: "vmux://settings/#appearance".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().trigger(UiPageReady { page });
        app.update();
        assert_eq!(
            app.world()
                .get::<crate::UiState<PageLocationUiState>>(page)
                .and_then(|state| state.retained.as_ref()),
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
                .and_then(|state| state.retained.as_ref()),
            Some(&PageLocationUiState {
                fragment: "shortcuts".to_string(),
            })
        );
    }
}
