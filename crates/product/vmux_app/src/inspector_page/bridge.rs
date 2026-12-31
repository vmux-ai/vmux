use bevy_app::{App, Plugin};
use vmux_contract::NewTabRequest;
use vmux_ecs::{MessageMapPlugin, UiEventMessagePlugin, UiStateMapPlugin};
use vmux_inspector::{
    FilterRequest, PromptDispatchRequest, RefreshRequest, SelectEntityRequest, SelectPluginRequest,
    SelectResourceRequest, SelectSectionRequest, SelectViewRequest, Snapshot,
};

use super::contract::{
    InspectorFilterRequest, InspectorRefreshRequest, InspectorSelectEntityRequest,
    InspectorSelectPluginRequest, InspectorSelectResourceRequest, InspectorSelectSectionRequest,
    InspectorSelectViewRequest, InspectorUiState,
};

pub(super) struct InspectorEventBridgePlugin;

impl Plugin for InspectorEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStateMapPlugin::<Snapshot, InspectorUiState>::default(),
            MessageMapPlugin::<PromptDispatchRequest, NewTabRequest> {
                map: |req| {
                    Some(NewTabRequest {
                        url: "vmux://sessions/".to_string(),
                        pending_prompt: Some(req.prompt.clone()),
                    })
                },
            },
            UiEventMessagePlugin::<InspectorSelectViewRequest, SelectViewRequest> {
                map: |target, p| SelectViewRequest {
                    target,
                    view: p.view,
                },
            },
            UiEventMessagePlugin::<InspectorSelectSectionRequest, SelectSectionRequest> {
                map: |target, p| SelectSectionRequest {
                    target,
                    section: p.section,
                },
            },
            UiEventMessagePlugin::<InspectorFilterRequest, FilterRequest> {
                map: |target, p| FilterRequest {
                    target,
                    search: p.search.clone(),
                    component_filter: p.component_filter.clone(),
                    plugin_owner: p.plugin_owner.clone(),
                    offset: p.offset,
                },
            },
            UiEventMessagePlugin::<InspectorSelectPluginRequest, SelectPluginRequest> {
                map: |target, p| SelectPluginRequest {
                    target,
                    plugin_id: p.plugin_id.clone(),
                },
            },
            UiEventMessagePlugin::<InspectorSelectEntityRequest, SelectEntityRequest> {
                map: |target, p| SelectEntityRequest {
                    target,
                    entity: p.entity,
                },
            },
            UiEventMessagePlugin::<InspectorSelectResourceRequest, SelectResourceRequest> {
                map: |target, p| SelectResourceRequest {
                    target,
                    resource_name: p.resource_name.clone(),
                },
            },
            UiEventMessagePlugin::<InspectorRefreshRequest, RefreshRequest> {
                map: |target, p| RefreshRequest {
                    target,
                    force: p.force,
                },
            },
        ));
    }
}
