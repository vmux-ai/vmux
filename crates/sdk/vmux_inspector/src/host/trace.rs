use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{Has, IntoScheduleConfigs, MessageWriter, PopulatedMessageReader, Query};
use vmux_inspect::TraceControlRequest;

use super::service_bridge::{ServiceInspectControlRequest, ServiceRuntime};
use super::socket_bridge::RuntimeTarget;
use super::{InspectorStage, Session};
use crate::{
    SelectTraceRequest, TraceClearRequest, TraceFilterRequest, TraceLoadMoreRequest,
    TraceStreamFollowRequest, TraceStreamLevelRequest, TraceStreamModeRequest, TraceToggleRequest,
};

pub(super) struct TraceHostPlugin;

impl Plugin for TraceHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                toggle,
                clear,
                filter,
                select,
                load_more,
                set_stream_mode,
                set_stream_follow,
                toggle_stream_level,
            )
                .in_set(InspectorStage::Handle),
        );
    }
}

fn toggle(
    mut requests: PopulatedMessageReader<TraceToggleRequest>,
    targets: Query<(&RuntimeTarget, Has<ServiceRuntime>)>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut Session>,
    mut local_control: MessageWriter<TraceControlRequest>,
    mut remote_control: MessageWriter<ServiceInspectControlRequest>,
) {
    for request in requests.read() {
        let page = request.target;
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        let is_service = !session.active_runtime.is_empty()
            && targets
                .iter()
                .any(|(t, is_svc)| is_svc && t.0.id == session.active_runtime);
        let is_external = !session.active_runtime.is_empty()
            && (targets
                .iter()
                .any(|(t, _)| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if is_service {
            remote_control.write(ServiceInspectControlRequest {
                page,
                generation: session.runtime_generation,
                recording: Some(request.recording),
                clear: false,
            });
        } else if is_external {
            session.status_error =
                Some("Trace control is not supported for this runtime".to_string());
        } else {
            local_control.write(TraceControlRequest {
                correlation_id: 0,
                recording: Some(request.recording),
                clear: false,
            });
        }
        session.dirty = true;
    }
}

fn clear(
    mut requests: PopulatedMessageReader<TraceClearRequest>,
    targets: Query<(&RuntimeTarget, Has<ServiceRuntime>)>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut Session>,
    mut local_control: MessageWriter<TraceControlRequest>,
    mut remote_control: MessageWriter<ServiceInspectControlRequest>,
) {
    for request in requests.read() {
        let page = request.target;
        let Ok(mut session) = sessions.get_mut(page) else {
            continue;
        };
        let is_service = !session.active_runtime.is_empty()
            && targets
                .iter()
                .any(|(t, is_svc)| is_svc && t.0.id == session.active_runtime);
        let is_external = !session.active_runtime.is_empty()
            && (targets
                .iter()
                .any(|(t, _)| t.0.id == session.active_runtime)
                || (!local.is_empty() && !local.iter().any(|id| id.id == session.active_runtime)));
        if is_service {
            session.selected_trace_seq = None;
            session.trace_limit = 200;
            session.trace_loading_more = false;
            remote_control.write(ServiceInspectControlRequest {
                page,
                generation: session.runtime_generation,
                recording: None,
                clear: true,
            });
        } else if is_external {
            session.status_error =
                Some("Trace control is not supported for this runtime".to_string());
        } else {
            session.selected_trace_seq = None;
            session.trace_limit = 200;
            session.trace_loading_more = false;
            local_control.write(TraceControlRequest {
                correlation_id: 0,
                recording: None,
                clear: true,
            });
        }
        session.dirty = true;
    }
}

fn filter(
    mut requests: PopulatedMessageReader<TraceFilterRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.trace_boundary = request.boundary;
            session.trace_search = request.search.clone();
            session.trace_entity = request.entity;
            session.trace_from_seq = request.from_seq;
            session.trace_to_seq = request.to_seq;
            session.trace_limit = 200;
            session.trace_loading_more = false;
            session.remote_refresh_needed = !session.active_runtime.is_empty()
                && (targets.iter().any(|t| t.0.id == session.active_runtime)
                    || (!local.is_empty()
                        && !local.iter().any(|id| id.id == session.active_runtime)));
            session.dirty = true;
        }
    }
}

fn select(
    mut requests: PopulatedMessageReader<SelectTraceRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.selected_trace_seq = request.sequence;
            session.dirty = true;
        }
    }
}

fn load_more(
    mut requests: PopulatedMessageReader<TraceLoadMoreRequest>,
    targets: Query<&RuntimeTarget>,
    local: Query<&vmux_inspect::RuntimeIdentity>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            let current = session.trace_limit.clamp(200, 500);
            if session.trace_loading_more || current >= 500 {
                continue;
            }
            session.trace_limit = current.saturating_add(100).min(500);
            session.trace_loading_more = true;
            session.remote_refresh_needed = !session.active_runtime.is_empty()
                && (targets.iter().any(|t| t.0.id == session.active_runtime)
                    || (!local.is_empty()
                        && !local.iter().any(|id| id.id == session.active_runtime)));
            session.dirty = true;
        }
    }
}

fn set_stream_mode(
    mut requests: PopulatedMessageReader<TraceStreamModeRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.trace_stream_mode = request.stream_mode;
            session.dirty = true;
        }
    }
}

fn set_stream_follow(
    mut requests: PopulatedMessageReader<TraceStreamFollowRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.trace_stream_unfollow = !request.follow_tail;
            session.dirty = true;
        }
    }
}

fn toggle_stream_level(
    mut requests: PopulatedMessageReader<TraceStreamLevelRequest>,
    mut sessions: Query<&mut Session>,
) {
    for request in requests.read() {
        if let Ok(mut session) = sessions.get_mut(request.target) {
            session.trace_stream_level_mask ^= request.level_bit;
            session.dirty = true;
        }
    }
}
