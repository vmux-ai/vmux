use bevy::prelude::{App, EntityEvent, MessageWriter, On, Plugin, Query};
use bevy_cef::prelude::UiInput;
use vmux_inspect::InspectTraceControlRequest;

use super::InspectorSession;
use super::service_bridge::{RuntimeScope, ServiceInspectControlRequest};
use crate::{
    InspectorSelectTraceRequest, InspectorTraceClearRequest, InspectorTraceFilterRequest,
    InspectorTraceToggleRequest,
};

pub(super) struct TraceHostPlugin;

impl Plugin for TraceHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_trace_toggle)
            .add_observer(on_trace_clear)
            .add_observer(on_trace_filter)
            .add_observer(on_select_trace);
    }
}

fn on_trace_toggle(
    event: On<UiInput<InspectorTraceToggleRequest>>,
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

fn on_trace_clear(
    event: On<UiInput<InspectorTraceClearRequest>>,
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
        local_control.write(InspectTraceControlRequest {
            correlation_id: 0,
            recording: None,
            clear: true,
        });
    }
    session.dirty = true;
}

fn on_trace_filter(
    event: On<UiInput<InspectorTraceFilterRequest>>,
    scope: RuntimeScope,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.trace_boundary = event.payload.boundary;
        session.trace_search = event.payload.search.clone();
        session.trace_entity = event.payload.entity;
        session.trace_from_seq = event.payload.from_seq;
        session.trace_to_seq = event.payload.to_seq;
        session.remote_refresh_needed = scope.is_external(&session);
        session.dirty = true;
    }
}

fn on_select_trace(
    event: On<UiInput<InspectorSelectTraceRequest>>,
    mut sessions: Query<&mut InspectorSession>,
) {
    if let Ok(mut session) = sessions.get_mut(event.event_target()) {
        session.selected_trace_seq = event.payload.sequence;
        session.dirty = true;
    }
}
