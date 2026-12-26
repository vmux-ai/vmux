use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{EntityEvent, MessageWriter, On, Query};
use vmux_ecs::UiEvent;
use vmux_inspect::InspectTraceControlRequest;

use super::InspectorSession;
use super::service_bridge::{RuntimeScope, ServiceInspectControlRequest};
use crate::{
    InspectorSelectTraceRequest, InspectorTraceClearRequest, InspectorTraceFilterRequest,
    InspectorTraceLoadMoreRequest, InspectorTraceStreamFollowRequest,
    InspectorTraceStreamLevelRequest, InspectorTraceStreamModeRequest, InspectorTraceToggleRequest,
};

pub(super) struct TraceHostPlugin;

impl Plugin for TraceHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_toggle)
            .add_observer(on_clear)
            .add_observer(on_filter)
            .add_observer(on_select)
            .add_observer(on_load_more)
            .add_observer(on_stream_mode)
            .add_observer(on_stream_follow)
            .add_observer(on_stream_level);
    }
}

fn on_toggle(
    event: On<UiEvent<InspectorTraceToggleRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
    mut local_control: MessageWriter<InspectTraceControlRequest>,
    mut remote_control: MessageWriter<ServiceInspectControlRequest>,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    if scope.is_service(&session) {
        remote_control.write(ServiceInspectControlRequest {
            page,
            generation: session.runtime_generation,
            recording: Some(event.payload.recording),
            clear: false,
        });
    } else if scope.is_external(&session) {
        session.status_error = Some("Trace control is not supported for this runtime".to_string());
    } else {
        local_control.write(InspectTraceControlRequest {
            correlation_id: 0,
            recording: Some(event.payload.recording),
            clear: false,
        });
    }
    session.dirty = true;
}

fn on_clear(
    event: On<UiEvent<InspectorTraceClearRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
    mut local_control: MessageWriter<InspectTraceControlRequest>,
    mut remote_control: MessageWriter<ServiceInspectControlRequest>,
) {
    let page = event.event_target();
    let Ok(mut session) = sessions.get_mut(page) else {
        return;
    };
    if scope.is_service(&session) {
        session.selected_trace_seq = None;
        session.trace_limit = 200;
        session.trace_loading_more = false;
        remote_control.write(ServiceInspectControlRequest {
            page,
            generation: session.runtime_generation,
            recording: None,
            clear: true,
        });
    } else if scope.is_external(&session) {
        session.status_error = Some("Trace control is not supported for this runtime".to_string());
    } else {
        session.selected_trace_seq = None;
        session.trace_limit = 200;
        session.trace_loading_more = false;
        local_control.write(InspectTraceControlRequest {
            correlation_id: 0,
            recording: None,
            clear: true,
        });
    }
    session.dirty = true;
}

fn on_filter(
    event: On<UiEvent<InspectorTraceFilterRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.trace_boundary = event.payload.boundary;
        session.trace_search = event.payload.search.clone();
        session.trace_entity = event.payload.entity;
        session.trace_from_seq = event.payload.from_seq;
        session.trace_to_seq = event.payload.to_seq;
        session.trace_limit = 200;
        session.trace_loading_more = false;
        session.remote_refresh_needed = scope.is_external(&session);
        session.dirty = true;
    }
}

fn on_select(
    event: On<UiEvent<InspectorSelectTraceRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_trace_seq = event.payload.sequence;
        session.dirty = true;
    }
}

fn on_load_more(
    event: On<UiEvent<InspectorTraceLoadMoreRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        let current = session.trace_limit.clamp(200, 500);
        if session.trace_loading_more || current >= 500 {
            return;
        }
        session.trace_limit = current.saturating_add(100).min(500);
        session.trace_loading_more = true;
        session.remote_refresh_needed = scope.is_external(&session);
        session.dirty = true;
    }
}

fn on_stream_mode(
    event: On<UiEvent<InspectorTraceStreamModeRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.trace_stream_mode = event.payload.stream_mode;
        session.dirty = true;
    }
}

fn on_stream_follow(
    event: On<UiEvent<InspectorTraceStreamFollowRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.trace_stream_unfollow = !event.payload.follow_tail;
        session.dirty = true;
    }
}

fn on_stream_level(
    event: On<UiEvent<InspectorTraceStreamLevelRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.trace_stream_level_mask ^= event.payload.level_bit;
        session.dirty = true;
    }
}
