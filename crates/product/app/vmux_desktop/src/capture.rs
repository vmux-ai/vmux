use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_window::prelude::*;
use vmux_capture::{CaptureSize, CaptureTarget, CropRect};
use vmux_command::WriteCommandRequests;
use vmux_contract::TuiWindow;
use vmux_ecs::Active;
use vmux_flex::NodeRect;
use vmux_flex::prelude::ComputedNode;
use vmux_input::RecordingSettings;
use vmux_layout::protocol::NodeKind;
use vmux_layout::window::WindowHost;
use vmux_profile::ActiveProfileQuery;
use vmux_profile::Product;

#[cfg(feature = "recording")]
use vmux_capture::recording::{
    CaptureRecordingCancelRequest, CaptureRecordingStartRequest, CaptureRecordingStartResponse,
    CaptureRecordingStopRequest, CaptureRecordingStopResponse, RecordingPlugin, RecordingSet,
    RecordingStatus,
};
#[cfg(feature = "screenshots")]
use vmux_capture::screenshots::{
    CaptureScreenshotRequest, CaptureScreenshotResponse, ScreenshotPlugin, ScreenshotSet,
};
#[cfg(feature = "recording")]
use vmux_ecs::EntityTarget;
#[cfg(feature = "recording")]
use vmux_input::{
    RecordStartRequest, RecordStartResponse, RecordStopRequest, RecordStopResponse, RecordingInfo,
};
#[cfg(feature = "screenshots")]
use vmux_input::{ScreenshotImage, ScreenshotRequest, ScreenshotResponse};
#[cfg(feature = "recording")]
use vmux_profile::{ActiveProfile, ProfileDirectories};

pub(crate) struct CapturePlugin;

impl Plugin for CapturePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "screenshots")]
        app.add_plugins(ScreenshotPlugin)
            .add_message::<ScreenshotRequest>()
            .add_message::<ScreenshotResponse>()
            .add_systems(
                Update,
                forward_screenshot_requests
                    .after(WriteCommandRequests)
                    .before(ScreenshotSet),
            )
            .add_systems(Update, forward_screenshot_responses.after(ScreenshotSet));

        #[cfg(all(feature = "recording", feature = "tray"))]
        app.add_plugins(crate::capture_tray::RecordingTrayPlugin);

        #[cfg(feature = "recording")]
        app.add_plugins(RecordingPlugin)
            .add_message::<RecordStartRequest>()
            .add_message::<RecordStartResponse>()
            .add_message::<RecordStopRequest>()
            .add_message::<RecordStopResponse>()
            .add_systems(Startup, spawn_profile_guard)
            .add_systems(
                Update,
                (
                    forward_recording_start_requests,
                    arm_recording_profile_guard,
                    forward_recording_stop_requests,
                    watch_recording_profile,
                )
                    .chain()
                    .after(WriteCommandRequests)
                    .before(RecordingSet),
            )
            .add_systems(
                Update,
                (
                    forward_recording_start_responses,
                    forward_recording_stop_responses,
                )
                    .after(RecordingSet),
            );
    }
}

#[cfg(feature = "screenshots")]
fn forward_screenshot_requests(
    mut requests: MessageReader<ScreenshotRequest>,
    mut capture_requests: MessageWriter<CaptureScreenshotRequest>,
    mut responses: MessageWriter<ScreenshotResponse>,
    settings: Query<&RecordingSettings>,
    profiles: Query<ActiveProfileQuery>,
    windows: Query<(Entity, &Window, Has<Active>, Has<TuiWindow>)>,
    nodes: Query<(Option<&ComputedNode>, Option<&ChildOf>, Option<&WindowHost>)>,
) {
    let custom_dir = settings
        .iter()
        .next()
        .and_then(|s| s.output_dir.as_deref())
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let focused_window = windows
        .iter()
        .find(|(_, _, active, tui)| *active && !*tui)
        .map(|(entity, ..)| entity);
    for req in requests.read() {
        let resolved: Result<CaptureScreenshotRequest, String> = 'resolve: {
            if !Product::screen() {
                break 'resolve Err("Screen capture is disabled by this application.".into());
            }
            let pane = req.pane.as_deref();
            let (mut pane_window, mut computed) = (None, None);
            if let Some(mut entity) = pane
                .and_then(|id| NodeKind::parse_id(id).ok())
                .and_then(|(_, bits)| Entity::try_from_bits(bits))
            {
                let mut depth = 0usize;
                while let Ok((node, parent, host)) = nodes.get(entity) {
                    if depth < 8 {
                        computed = computed.or(node.copied());
                    }
                    pane_window = pane_window.or(host.map(|host| host.0));
                    if pane_window.is_some() && (computed.is_some() || depth >= 7) {
                        break;
                    }
                    let Some(parent) = parent else { break };
                    entity = parent.get();
                    depth += 1;
                }
            }
            let Some(window) = pane_window.or(focused_window) else {
                break 'resolve Err("no focused vmux window".into());
            };
            let Ok((_, native_window, _, _)) = windows.get(window) else {
                break 'resolve Err("focused vmux window not found".into());
            };
            let res = &native_window.resolution;
            let size = CaptureSize::new(res.physical_width(), res.physical_height());
            let crop = if let Some(id) = pane {
                let Some(n) = computed else {
                    break 'resolve Err(format!("pane not found: {id}"));
                };
                let min = NodeRect::from(n).min();
                Some(CropRect::clamp(min.x, min.y, n.size.x, n.size.y, size))
            } else {
                None
            };
            let output_dir = match custom_dir.clone() {
                Some(path) => path,
                None => match profiles.single() {
                    Ok(profile) => profile.directories.0.recording(),
                    Err(_) => break 'resolve Err("no active capture profile".into()),
                },
            };
            Ok(CaptureScreenshotRequest {
                request_id: req.request_id,
                target: CaptureTarget {
                    window,
                    size,
                    scale: res.scale_factor() as f64,
                    crop,
                },
                output_dir,
            })
        };
        match resolved {
            Ok(request) => {
                capture_requests.write(request);
            }
            Err(message) => {
                responses.write(ScreenshotResponse {
                    request_id: req.request_id,
                    result: Err(message),
                });
            }
        }
    }
}

#[cfg(feature = "screenshots")]
fn forward_screenshot_responses(
    mut responses: MessageReader<CaptureScreenshotResponse>,
    mut output: MessageWriter<ScreenshotResponse>,
) {
    for response in responses.read() {
        output.write(ScreenshotResponse {
            request_id: response.request_id,
            result: response.result.clone().map(|image| ScreenshotImage {
                path: image.path.to_string_lossy().into_owned(),
                png: image.png,
                width: image.width,
                height: image.height,
            }),
        });
    }
}

#[cfg(feature = "recording")]
#[derive(Component, Default)]
struct RecordingProfileGuard(Option<RecordingProfileScope>);

#[cfg(feature = "recording")]
struct RecordingProfileScope {
    entity: EntityTarget<ActiveProfile>,
    identity: vmux_profile::Profile,
    namespace: PathBuf,
}

#[cfg(feature = "recording")]
fn spawn_profile_guard(mut commands: Commands) {
    commands.spawn((
        Name::new("Recording profile guard"),
        RecordingProfileGuard::default(),
    ));
}

#[cfg(feature = "recording")]
fn forward_recording_start_requests(
    mut requests: MessageReader<RecordStartRequest>,
    mut capture_requests: MessageWriter<CaptureRecordingStartRequest>,
    mut responses: MessageWriter<RecordStartResponse>,
    settings: Query<&RecordingSettings>,
    profiles: Query<ActiveProfileQuery>,
    windows: Query<(Entity, &Window, Has<Active>, Has<TuiWindow>)>,
    nodes: Query<(Option<&ComputedNode>, Option<&ChildOf>, Option<&WindowHost>)>,
) {
    let focused_window = windows
        .iter()
        .find(|(_, _, active, tui)| *active && !*tui)
        .map(|(entity, ..)| entity);
    for request in requests.read() {
        let resolved: Result<CaptureRecordingStartRequest, String> = 'resolve: {
            if !Product::screen() {
                break 'resolve Err("Screen recording is disabled by this application.".into());
            }
            let pane = request.pane.as_deref();
            let (mut pane_window, mut computed) = (None, None);
            if let Some(mut entity) = pane
                .and_then(|id| NodeKind::parse_id(id).ok())
                .and_then(|(_, bits)| Entity::try_from_bits(bits))
            {
                let mut depth = 0usize;
                while let Ok((node, parent, host)) = nodes.get(entity) {
                    if depth < 8 {
                        computed = computed.or(node.copied());
                    }
                    pane_window = pane_window.or(host.map(|host| host.0));
                    if pane_window.is_some() && (computed.is_some() || depth >= 7) {
                        break;
                    }
                    let Some(parent) = parent else { break };
                    entity = parent.get();
                    depth += 1;
                }
            }
            let Some(window) = pane_window.or(focused_window) else {
                break 'resolve Err("no focused vmux window".into());
            };
            let Ok((_, native_window, _, _)) = windows.get(window) else {
                break 'resolve Err("focused vmux window not found".into());
            };
            let res = &native_window.resolution;
            let size = CaptureSize::new(res.physical_width(), res.physical_height());
            let crop = if let Some(id) = pane {
                let Some(n) = computed else {
                    break 'resolve Err(format!("pane not found: {id}"));
                };
                let min = NodeRect::from(n).min();
                Some(CropRect::clamp(min.x, min.y, n.size.x, n.size.y, size))
            } else {
                None
            };
            let Ok(current) = profiles.single() else {
                break 'resolve Err("no active recording profile".into());
            };
            let paths = &current.directories.0;
            let output_dir = settings
                .iter()
                .next()
                .and_then(|s| s.output_dir.as_deref())
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| paths.recording());
            Ok(CaptureRecordingStartRequest {
                request_id: request.request_id,
                target: CaptureTarget {
                    window,
                    size,
                    scale: res.scale_factor() as f64,
                    crop,
                },
                output_dir,
                temporary_root: paths.recording(),
                gif: request.gif,
                max_secs: request.max_secs,
                show_cursor: request.show_cursor,
            })
        };
        match resolved {
            Ok(start) => {
                capture_requests.write(start);
            }
            Err(error) => {
                responses.write(RecordStartResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
            }
        }
    }
}

#[cfg(feature = "recording")]
fn arm_recording_profile_guard(
    mut started: MessageReader<CaptureRecordingStartRequest>,
    mut guard: Query<&mut RecordingProfileGuard>,
    status: Query<&RecordingStatus>,
    profiles: Query<ActiveProfileQuery>,
) {
    if started.read().next().is_none() {
        return;
    }
    let Ok(current) = profiles.single() else {
        return;
    };
    let idle = status
        .single()
        .is_ok_and(|recording| matches!(recording, RecordingStatus::Idle));
    if let Ok(mut guard) = guard.single_mut()
        && (guard.0.is_none() || idle)
    {
        guard.0 = Some(RecordingProfileScope {
            entity: EntityTarget::new(current.entity),
            identity: current.profile.0.clone(),
            namespace: current.directories.0.shared_data(),
        });
    }
}

#[cfg(feature = "recording")]
fn forward_recording_stop_requests(
    mut requests: MessageReader<RecordStopRequest>,
    mut capture_requests: MessageWriter<CaptureRecordingStopRequest>,
) {
    for request in requests.read() {
        capture_requests.write(CaptureRecordingStopRequest {
            request_id: request.request_id,
            dir: request.dir.as_ref().map(PathBuf::from),
            name: request.name.clone(),
        });
    }
}

#[cfg(feature = "recording")]
fn watch_recording_profile(
    mut guard: Query<&mut RecordingProfileGuard>,
    status: Query<&RecordingStatus>,
    profiles: Query<(&ActiveProfile, &ProfileDirectories)>,
    mut cancel: MessageWriter<CaptureRecordingCancelRequest>,
) {
    let Ok(mut guard) = guard.single_mut() else {
        return;
    };
    let Some(scope) = guard.0.as_ref() else {
        return;
    };
    let active = status
        .single()
        .is_ok_and(|status| !matches!(status, RecordingStatus::Idle));
    let valid = profiles
        .get(vmux_ecs::EntityTargetOps(scope.entity).entity())
        .is_ok_and(|(profile, paths)| {
            profile.0 == scope.identity && paths.0.shared_data() == scope.namespace
        });
    if !valid {
        if active {
            cancel.write(CaptureRecordingCancelRequest {
                reason: Some("recording source was retired".into()),
            });
        }
        guard.0 = None;
    }
}

#[cfg(feature = "recording")]
fn forward_recording_start_responses(
    mut responses: MessageReader<CaptureRecordingStartResponse>,
    mut output: MessageWriter<RecordStartResponse>,
) {
    for response in responses.read() {
        output.write(RecordStartResponse {
            request_id: response.request_id,
            result: response.result.clone(),
        });
    }
}

#[cfg(feature = "recording")]
fn forward_recording_stop_responses(
    mut responses: MessageReader<CaptureRecordingStopResponse>,
    mut output: MessageWriter<RecordStopResponse>,
) {
    for response in responses.read() {
        output.write(RecordStopResponse {
            request_id: response.request_id,
            result: response.result.clone().map(|info| RecordingInfo {
                mp4_path: info.mp4_path.to_string_lossy().into_owned(),
                gif_path: info
                    .gif_path
                    .map(|path| path.to_string_lossy().into_owned()),
                duration_ms: info.duration_ms,
                bytes: info.bytes,
                auto_stopped: info.auto_stopped,
            }),
        });
    }
}

#[cfg(all(test, feature = "screenshots"))]
mod tests {
    use bevy_state::app::StatesPlugin;
    use vmux_ecs::time::TimePlugin;

    use super::*;

    #[test]
    fn missing_profile_refuses_screenshot_before_native_capture() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            StatesPlugin,
            CapturePlugin,
        ))
        .add_message::<ScreenshotRequest>()
        .add_message::<ScreenshotResponse>();
        app.world_mut().spawn(RecordingSettings::default());
        app.world_mut().spawn((Window::default(), Active));
        app.world_mut().write_message(ScreenshotRequest {
            request_id: [41; 16],
            pane: None,
        });
        app.update();
        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ScreenshotResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].request_id, [41; 16]);
        match &responses[0].result {
            Err(error) => assert_eq!(error, "no active capture profile"),
            Ok(_) => panic!("a missing Profile must refuse before native capture"),
        }
    }

    #[test]
    fn invalid_pane_entity_bits_return_error_instead_of_panicking() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            StatesPlugin,
            CapturePlugin,
        ))
        .add_message::<ScreenshotRequest>()
        .add_message::<ScreenshotResponse>();
        app.world_mut().spawn(RecordingSettings::default());
        app.world_mut().spawn((Window::default(), Active));
        for (idx, pane) in ["pane:0", "pane:4294967296"].into_iter().enumerate() {
            app.world_mut().write_message(ScreenshotRequest {
                request_id: [idx as u8 + 1; 16],
                pane: Some(pane.to_string()),
            });
        }
        app.update();
        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ScreenshotResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 2);
        assert_eq!(
            responses[0].result.as_ref().err().map(String::as_str),
            Some("pane not found: pane:0")
        );
        assert_eq!(
            responses[1].result.as_ref().err().map(String::as_str),
            Some("pane not found: pane:4294967296")
        );
    }
}
