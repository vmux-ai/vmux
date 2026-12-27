use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_command::WriteCommandRequests;
use vmux_input::{RecordStartRequest, RecordStartResponse, RecordStopRequest, RecordStopResponse};

pub(crate) struct RecordingDisabledPlugin;

impl Plugin for RecordingDisabledPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (reject_starts, reject_stops).after(WriteCommandRequests),
        );
    }
}

fn reject_starts(
    mut requests: MessageReader<RecordStartRequest>,
    mut responses: MessageWriter<RecordStartResponse>,
) {
    for request in requests.read() {
        responses.write(RecordStartResponse {
            request_id: request.request_id,
            result: Err("recording is disabled in this build".to_string()),
        });
    }
}

fn reject_stops(
    mut requests: MessageReader<RecordStopRequest>,
    mut responses: MessageWriter<RecordStopResponse>,
) {
    for request in requests.read() {
        responses.write(RecordStopResponse {
            request_id: request.request_id,
            result: Err("recording is disabled in this build".to_string()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn recording_requests_receive_disabled_responses() {
        let mut app = App::new();
        app.add_message::<RecordStartRequest>()
            .add_message::<RecordStartResponse>()
            .add_message::<RecordStopRequest>()
            .add_message::<RecordStopResponse>()
            .add_systems(Update, (reject_starts, reject_stops));
        app.world_mut()
            .resource_mut::<Messages<RecordStartRequest>>()
            .write(RecordStartRequest {
                request_id: [8; 16],
                gif: false,
                max_secs: 30,
                pane: None,
                show_cursor: true,
            });
        app.world_mut()
            .resource_mut::<Messages<RecordStopRequest>>()
            .write(RecordStopRequest {
                request_id: [9; 16],
                dir: None,
                name: None,
            });

        app.update();

        let starts = app.world().resource::<Messages<RecordStartResponse>>();
        let mut start_cursor = starts.get_cursor();
        assert_eq!(
            start_cursor
                .read(starts)
                .next()
                .expect("disabled start response")
                .result
                .as_ref()
                .unwrap_err(),
            "recording is disabled in this build"
        );
        let stops = app.world().resource::<Messages<RecordStopResponse>>();
        let mut stop_cursor = stops.get_cursor();
        let response = stop_cursor
            .read(stops)
            .next()
            .expect("disabled stop response");
        assert!(matches!(
            &response.result,
            Err(message) if message == "recording is disabled in this build"
        ));
    }
}
