use bevy_app::{App, Plugin};
use vmux_ecs::UiEventTriggerPlugin;
use vmux_git::event as headless;

use super::super::contract::{
    BranchFilesNextRequest, BranchFilesRetryRequest, CatalogNextRequest, CatalogRetryRequest,
    ConfigEditRequest, DiffNextRequest, DiffRetryRequest, DiffRevealRequest, DiffSeekRequest,
    UpdateCheckRequest,
};

pub(super) struct DiffBridgePlugin;

impl Plugin for DiffBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventTriggerPlugin::<BranchFilesNextRequest, headless::BranchFilesNextRequest> {
                map: |page, _| headless::BranchFilesNextRequest { page },
            },
            UiEventTriggerPlugin::<BranchFilesRetryRequest, headless::BranchFilesRetryRequest> {
                map: |page, _| headless::BranchFilesRetryRequest { page },
            },
            UiEventTriggerPlugin::<CatalogNextRequest, headless::CatalogNextRequest> {
                map: |page, p| headless::CatalogNextRequest {
                    page,
                    catalog: p.catalog,
                },
            },
            UiEventTriggerPlugin::<CatalogRetryRequest, headless::CatalogRetryRequest> {
                map: |page, p| headless::CatalogRetryRequest {
                    page,
                    catalog: p.catalog,
                },
            },
            UiEventTriggerPlugin::<DiffRevealRequest, headless::DiffRevealRequest> {
                map: |page, p| headless::DiffRevealRequest {
                    page,
                    generation: p.generation,
                    revision: p.revision,
                    start: p.start,
                    end: p.end,
                },
            },
            UiEventTriggerPlugin::<DiffNextRequest, headless::DiffNextRequest> {
                map: |page, p| headless::DiffNextRequest {
                    page,
                    generation: p.generation,
                    revision: p.revision,
                },
            },
            UiEventTriggerPlugin::<DiffSeekRequest, headless::DiffSeekRequest> {
                map: |page, p| headless::DiffSeekRequest {
                    page,
                    generation: p.generation,
                    revision: p.revision,
                    path: p.path.clone(),
                },
            },
            UiEventTriggerPlugin::<DiffRetryRequest, headless::DiffRetryRequest> {
                map: |page, _| headless::DiffRetryRequest { page },
            },
            UiEventTriggerPlugin::<ConfigEditRequest, headless::ConfigEditRequest> {
                map: |page, p| headless::ConfigEditRequest {
                    page,
                    repo_root: p.repo_root.clone(),
                },
            },
            UiEventTriggerPlugin::<UpdateCheckRequest, headless::UpdateCheckRequest> {
                map: |page, _| headless::UpdateCheckRequest { page },
            },
        ));
    }
}
