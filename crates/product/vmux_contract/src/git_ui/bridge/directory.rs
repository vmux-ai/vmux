use bevy_app::{App, Plugin};
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::event as headless;

use super::super::contract::{
    DirectoryActivateRequest, DirectoryAscendRequest, DirectoryDescendRequest,
    DirectoryNextRequest, DirectoryOpenRequest, DirectoryParentRequest, DirectoryPreviousRequest,
    DirectorySelectRequest, DirectoryToggleHiddenRequest,
};

pub(super) struct DirectoryBridgePlugin;

impl Plugin for DirectoryBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventTriggerPlugin::<DirectoryOpenRequest, headless::DirectoryOpenRequest> {
                map: |page, p| headless::DirectoryOpenRequest {
                    page,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<DirectorySelectRequest, headless::DirectorySelectRequest> {
                map: |page, p| headless::DirectorySelectRequest {
                    page,
                    index: p.index,
                },
            },
            UiEventTriggerPlugin::<DirectoryNextRequest, headless::DirectoryNextRequest> {
                map: |page, _| headless::DirectoryNextRequest { page },
            },
            UiEventTriggerPlugin::<DirectoryPreviousRequest, headless::DirectoryPreviousRequest> {
                map: |page, _| headless::DirectoryPreviousRequest { page },
            },
            UiEventTriggerPlugin::<DirectoryAscendRequest, headless::DirectoryAscendRequest> {
                map: |page, p| headless::DirectoryAscendRequest {
                    page,
                    target: p.target.clone(),
                },
            },
            UiEventTriggerPlugin::<DirectoryDescendRequest, headless::DirectoryDescendRequest> {
                map: |page, p| headless::DirectoryDescendRequest {
                    page,
                    target: p.target.clone(),
                },
            },
            UiEventTriggerPlugin::<DirectoryActivateRequest, headless::DirectoryActivateRequest> {
                map: |page, _| headless::DirectoryActivateRequest { page },
            },
            UiEventTriggerPlugin::<DirectoryParentRequest, headless::DirectoryParentRequest> {
                map: |page, _| headless::DirectoryParentRequest { page },
            },
            UiEventTriggerPlugin::<
                DirectoryToggleHiddenRequest,
                headless::DirectoryToggleHiddenRequest,
            > {
                map: |page, _| headless::DirectoryToggleHiddenRequest { page },
            },
        ));
    }
}
