use bevy_app::{App, Plugin};
use vmux_ecs::UiEventMessagePlugin;
#[cfg(debug_assertions)]
use vmux_inspector::{MutateComponentRequest, MutationUnlockRequest, RollbackMutationRequest};
use vmux_inspector::{
    SelectTraceRequest, TraceClearRequest, TraceFilterRequest, TraceLoadMoreRequest,
    TraceStreamFollowRequest, TraceStreamLevelRequest, TraceStreamModeRequest, TraceToggleRequest,
};

#[cfg(debug_assertions)]
use super::contract::{
    InspectorMutateComponentRequest, InspectorMutationUnlockRequest,
    InspectorRollbackMutationRequest,
};
use super::contract::{
    InspectorSelectTraceRequest, InspectorTraceClearRequest, InspectorTraceFilterRequest,
    InspectorTraceLoadMoreRequest, InspectorTraceStreamFollowRequest,
    InspectorTraceStreamLevelRequest, InspectorTraceStreamModeRequest, InspectorTraceToggleRequest,
};

pub(super) struct TraceEventBridgePlugin;

impl Plugin for TraceEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiEventMessagePlugin::<InspectorTraceToggleRequest, TraceToggleRequest> {
                map: |target, p| TraceToggleRequest {
                    target,
                    recording: p.recording,
                },
            },
            UiEventMessagePlugin::<InspectorTraceClearRequest, TraceClearRequest> {
                map: |target, _| TraceClearRequest { target },
            },
            UiEventMessagePlugin::<InspectorTraceFilterRequest, TraceFilterRequest> {
                map: |target, p| TraceFilterRequest {
                    target,
                    boundary: p.boundary,
                    search: p.search.clone(),
                    entity: p.entity,
                    from_seq: p.from_seq,
                    to_seq: p.to_seq,
                },
            },
            UiEventMessagePlugin::<InspectorSelectTraceRequest, SelectTraceRequest> {
                map: |target, p| SelectTraceRequest {
                    target,
                    sequence: p.sequence,
                },
            },
            UiEventMessagePlugin::<InspectorTraceLoadMoreRequest, TraceLoadMoreRequest> {
                map: |target, _| TraceLoadMoreRequest { target },
            },
            UiEventMessagePlugin::<InspectorTraceStreamModeRequest, TraceStreamModeRequest> {
                map: |target, p| TraceStreamModeRequest {
                    target,
                    stream_mode: p.stream_mode,
                },
            },
            UiEventMessagePlugin::<InspectorTraceStreamFollowRequest, TraceStreamFollowRequest> {
                map: |target, p| TraceStreamFollowRequest {
                    target,
                    follow_tail: p.follow_tail,
                },
            },
            UiEventMessagePlugin::<InspectorTraceStreamLevelRequest, TraceStreamLevelRequest> {
                map: |target, p| TraceStreamLevelRequest {
                    target,
                    level_bit: p.level_bit,
                },
            },
        ));
        #[cfg(debug_assertions)]
        app.add_plugins((
            UiEventMessagePlugin::<InspectorMutationUnlockRequest, MutationUnlockRequest> {
                map: |target, p| MutationUnlockRequest {
                    target,
                    unlocked: p.unlocked,
                },
            },
            UiEventMessagePlugin::<InspectorMutateComponentRequest, MutateComponentRequest> {
                map: |target, p| MutateComponentRequest {
                    target,
                    entity: p.entity,
                    component_name: p.component_name.clone(),
                    field_path: p.field_path.clone(),
                    new_value_json: p.new_value_json.clone(),
                    actor: p.actor,
                },
            },
            UiEventMessagePlugin::<InspectorRollbackMutationRequest, RollbackMutationRequest> {
                map: |target, p| RollbackMutationRequest {
                    target,
                    mutation_id: p.mutation_id.clone(),
                    actor: p.actor,
                },
            },
        ));
    }
}
