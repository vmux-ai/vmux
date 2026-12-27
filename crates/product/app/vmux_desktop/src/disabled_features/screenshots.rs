use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_command::WriteCommandRequests;
use vmux_input::{ScreenshotRequest, ScreenshotResponse};

pub(crate) struct ScreenshotsDisabledPlugin;

impl Plugin for ScreenshotsDisabledPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, reject.after(WriteCommandRequests));
    }
}

fn reject(
    mut requests: MessageReader<ScreenshotRequest>,
    mut responses: MessageWriter<ScreenshotResponse>,
) {
    for request in requests.read() {
        responses.write(ScreenshotResponse {
            request_id: request.request_id,
            result: Err("screenshots are disabled in this build".to_string()),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn screenshot_requests_receive_disabled_response() {
        let mut app = App::new();
        app.add_message::<ScreenshotRequest>()
            .add_message::<ScreenshotResponse>()
            .add_systems(Update, reject);
        app.world_mut()
            .resource_mut::<Messages<ScreenshotRequest>>()
            .write(ScreenshotRequest {
                request_id: [7; 16],
                pane: None,
            });

        app.update();

        let responses = app.world().resource::<Messages<ScreenshotResponse>>();
        let mut cursor = responses.get_cursor();
        let response = cursor.read(responses).next().expect("disabled response");
        assert_eq!(response.request_id, [7; 16]);
        assert!(matches!(
            &response.result,
            Err(message) if message == "screenshots are disabled in this build"
        ));
    }
}
