use std::path::PathBuf;

use bevy::ecs::relationship::Relationship;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_capture::{CaptureSize, CaptureTarget, CropRect};
use vmux_command::WriteCommandRequests;
use vmux_ecs::profile::ActiveProfileQuery;
use vmux_flex::prelude::ComputedNode;
use vmux_input::RecordingSettings;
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
use vmux_ecs::profile::{ActiveProfile, ProfileDirectories};
#[cfg(feature = "recording")]
use vmux_input::{
    RecordStartRequest, RecordStartResponse, RecordStopRequest, RecordStopResponse, RecordingInfo,
};
#[cfg(feature = "screenshots")]
use vmux_input::{ScreenshotImage, ScreenshotRequest, ScreenshotResponse};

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

#[derive(SystemParam)]
struct CaptureOutput<'w, 's> {
    settings: Query<'w, 's, &'static RecordingSettings>,
    profiles: Query<'w, 's, ActiveProfileQuery>,
}

impl CaptureOutput<'_, '_> {
    fn directory(&self, missing_error: &str) -> Result<PathBuf, String> {
        if let Some(path) = self
            .settings
            .iter()
            .next()
            .and_then(|settings| settings.output_dir.as_deref())
        {
            let path = path.trim();
            if !path.is_empty() {
                return Ok(PathBuf::from(path));
            }
        }
        let profile = self.profiles.single().map_err(|_| missing_error)?;
        Ok(profile.directories.0.recording())
    }
}

#[derive(SystemParam)]
struct CaptureSource<'w, 's> {
    focused_window: vmux_layout::window::FocusedWindow<'w, 's>,
    hierarchy: vmux_layout::window::WindowHierarchy<'w, 's>,
    windows: Query<'w, 's, (Entity, &'static Window)>,
    nodes: Query<'w, 's, &'static ComputedNode>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl CaptureSource<'_, '_> {
    fn resolve(&self, pane: Option<&str>) -> Result<CaptureTarget, String> {
        let pane_window = pane.and_then(|id| {
            let (_, bits) = vmux_layout::protocol::NodeKind::parse_id(id).ok()?;
            self.hierarchy.get(Entity::try_from_bits(bits)?)
        });
        let window = pane_window
            .or(self.focused_window.entity())
            .ok_or_else(|| "no focused vmux window".to_string())?;
        let (_, native_window) = self
            .windows
            .get(window)
            .map_err(|_| "focused vmux window not found".to_string())?;
        let size = CaptureSize::new(
            native_window.resolution.physical_width(),
            native_window.resolution.physical_height(),
        );
        let crop = match pane {
            Some(id) => Some(
                self.crop(id, size)
                    .ok_or_else(|| format!("pane not found: {id}"))?,
            ),
            None => None,
        };
        Ok(CaptureTarget {
            window,
            size,
            scale: native_window.resolution.scale_factor() as f64,
            crop,
        })
    }

    fn crop(&self, id: &str, image: CaptureSize) -> Option<CropRect> {
        let (_, bits) = vmux_layout::protocol::NodeKind::parse_id(id).ok()?;
        let mut entity = Entity::try_from_bits(bits)?;
        for _ in 0..8 {
            if let Ok(&computed) = self.nodes.get(entity) {
                let min = vmux_flex::NodeRect::from(computed).min();
                return Some(CropRect::clamp(
                    min.x,
                    min.y,
                    computed.size.x,
                    computed.size.y,
                    image,
                ));
            }
            entity = self.parents.get(entity).ok()?.get();
        }
        None
    }
}

#[cfg(feature = "screenshots")]
fn forward_screenshot_requests(
    mut requests: MessageReader<ScreenshotRequest>,
    mut capture_requests: MessageWriter<CaptureScreenshotRequest>,
    mut responses: MessageWriter<ScreenshotResponse>,
    output: CaptureOutput,
    source: CaptureSource,
) {
    let base_dir = output.directory("no active capture profile");
    for req in requests.read() {
        if !Product::screen() {
            responses.write(ScreenshotResponse {
                request_id: req.request_id,
                result: Err("Screen capture is disabled by this application.".into()),
            });
            continue;
        }
        let target = match source.resolve(req.pane.as_deref()) {
            Ok(target) => target,
            Err(message) => {
                responses.write(ScreenshotResponse {
                    request_id: req.request_id,
                    result: Err(message),
                });
                continue;
            }
        };
        let output_dir = match &base_dir {
            Ok(path) => path.clone(),
            Err(message) => {
                responses.write(ScreenshotResponse {
                    request_id: req.request_id,
                    result: Err(message.clone()),
                });
                continue;
            }
        };
        capture_requests.write(CaptureScreenshotRequest {
            request_id: req.request_id,
            target,
            output_dir,
        });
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
    mut guard: Query<&mut RecordingProfileGuard>,
    status: Query<&RecordingStatus>,
    output: CaptureOutput,
    source: CaptureSource,
) {
    for request in requests.read() {
        if !Product::screen() {
            responses.write(RecordStartResponse {
                request_id: request.request_id,
                result: Err("Screen recording is disabled by this application.".into()),
            });
            continue;
        }
        let target = match source.resolve(request.pane.as_deref()) {
            Ok(target) => target,
            Err(error) => {
                responses.write(RecordStartResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        let Ok(current) = output.profiles.single() else {
            responses.write(RecordStartResponse {
                request_id: request.request_id,
                result: Err("no active recording profile".into()),
            });
            continue;
        };
        let (owner, identity, paths) = (current.entity, &current.profile.0, &current.directories.0);
        let output_dir = match output.directory("no active recording profile") {
            Ok(path) => path,
            Err(error) => {
                responses.write(RecordStartResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        let idle = status
            .single()
            .is_ok_and(|recording| matches!(recording, RecordingStatus::Idle));
        if let Ok(mut guard) = guard.single_mut()
            && (guard.0.is_none() || idle)
        {
            guard.0 = Some(RecordingProfileScope {
                entity: EntityTarget::new(owner),
                identity: identity.clone(),
                namespace: paths.shared_data(),
            });
        }
        capture_requests.write(CaptureRecordingStartRequest {
            request_id: request.request_id,
            target,
            output_dir,
            temporary_root: paths.recording(),
            gif: request.gif,
            max_secs: request.max_secs,
            show_cursor: request.show_cursor,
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
    use super::*;

    #[test]
    fn missing_profile_refuses_screenshot_before_native_capture() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            CapturePlugin,
        ))
        .add_message::<ScreenshotRequest>()
        .add_message::<ScreenshotResponse>();
        app.world_mut().spawn(RecordingSettings::default());
        app.world_mut().spawn((Window::default(), vmux_ecs::Active));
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
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            CapturePlugin,
        ))
        .add_message::<ScreenshotRequest>()
        .add_message::<ScreenshotResponse>();
        app.world_mut().spawn(RecordingSettings::default());
        app.world_mut().spawn((Window::default(), vmux_ecs::Active));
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
