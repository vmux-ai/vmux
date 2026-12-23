use super::super::device::{AccessibilityTree, Axe, PngHeader, SimulatorDevice};
use super::super::input::{DeviceTouchSession, HidBroker, SimulatorClipboard, SimulatorKeyboard};
use super::super::media_jobs::MAX_MEDIA_READ_BYTES;
use super::super::stream::StreamServer;
use super::super::{DevicePixels, DevicePoints};
use super::{
    AttachedRoute, Attaching, Attempt, AttemptAxe, AttemptDevice, Busy, NativeTask, Phase, Pixels,
    Points, SessionSet,
};
use crate::platform::{HidBrokerPlatform, Host};
use crate::url::SimulatorRoute;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::process::{Command, Stdio};
use std::time::Duration;
use vmux_ecs::page::PageReady;
use vmux_ecs::{
    EntityTarget, JobWake, OperationCompleted, OperationState, OperationTarget, PageMetadata,
    TokioRuntime,
};

pub(super) struct AttachmentSessionPlugin;

impl Plugin for AttachmentSessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                read_points,
                read_pixels,
                connect_hid,
                connect_clipboard,
                connect_keyboard,
                start_stream,
                finish,
            )
                .chain()
                .in_set(SessionSet),
        );
    }
}

type PointRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttemptAxe,
        &'static AttemptDevice,
        Option<&'static Points>,
    ),
    Attaching,
>;

fn read_points(requests: PointRequests, wake: Option<Res<JobWake>>, mut commands: Commands) {
    for (entity, phase, state, axe, device, result) in &requests {
        if *phase != Phase::Points
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if result.is_some() {
            commands.entity(entity).insert(Phase::Pixels);
            continue;
        }
        let axe = axe.path.clone();
        let udid = device.udid.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                let points = (|| {
                    let output = Command::new(&axe)
                        .args(["describe-ui", "--udid", &udid])
                        .output()
                        .ok()?;
                    if !output.status.success() {
                        return None;
                    }
                    Option::<(f32, f32)>::from(AccessibilityTree(&output.stdout))
                })();
                Ok(Points(points))
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type PixelRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttemptAxe,
        &'static AttemptDevice,
        Option<&'static Pixels>,
    ),
    Attaching,
>;

fn read_pixels(requests: PixelRequests, wake: Option<Res<JobWake>>, mut commands: Commands) {
    for (entity, phase, state, axe, device, result) in &requests {
        if *phase != Phase::Pixels
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if result.is_some() {
            commands.entity(entity).insert(Phase::Hid);
            continue;
        }
        let axe = axe.path.clone();
        let udid = device.udid.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                let pixels = (|| {
                    let path = std::env::temp_dir().join(format!(
                        "vmux-simulator-{}-{}.png",
                        std::process::id(),
                        uuid::Uuid::new_v4().simple()
                    ));
                    let mut status = None;
                    for attempt in 0..5 {
                        match Command::new(&axe)
                            .args(["screenshot", "--udid", &udid, "--output"])
                            .arg(&path)
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status()
                        {
                            Ok(result) => {
                                status = Some(result);
                                break;
                            }
                            Err(error)
                                if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                                    && attempt < 4 =>
                            {
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            Err(_) => return None,
                        }
                    }
                    let status = status?;
                    if !status.success() {
                        let _ = std::fs::remove_file(path);
                        return None;
                    }
                    let bytes = vmux_path::BoundedFile::read_regular(&path, MAX_MEDIA_READ_BYTES);
                    let _ = std::fs::remove_file(path);
                    Option::<(u32, u32)>::from(PngHeader(&bytes.ok()?))
                })();
                Ok(Pixels(pixels))
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type HidRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttemptAxe,
        &'static AttemptDevice,
        Option<&'static HidBroker>,
    ),
    Attaching,
>;

fn connect_hid(
    requests: HidRequests,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, phase, state, axe, device, result) in &requests {
        if *phase != Phase::Hid
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if result.is_some() {
            commands.entity(entity).insert(Phase::Clipboard);
            continue;
        }
        let handle = runtime.handle.clone();
        let axe_path = axe.path.clone();
        let udid = device.udid.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                Host::start_hid_broker(&handle, axe_path, udid)
                    .map(|sender| HidBroker { sender })
                    .map_err(|error| format!("could not start simulator input: {error}"))
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type ClipboardRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttemptAxe,
        &'static AttemptDevice,
        Option<&'static SimulatorClipboard>,
    ),
    Attaching,
>;

fn connect_clipboard(
    requests: ClipboardRequests,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, phase, state, axe, device, result) in &requests {
        if *phase != Phase::Clipboard
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if result.is_some() {
            commands.entity(entity).insert(Phase::Keyboard);
            continue;
        }
        let axe = Axe::at(axe.path.clone());
        let device = SimulatorDevice::from(device);
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                SimulatorClipboard::start(&axe, &device)
                    .map_err(|error| format!("could not start simulator clipboard: {error}"))
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type KeyboardRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttemptAxe,
        &'static AttemptDevice,
        Option<&'static SimulatorKeyboard>,
    ),
    Attaching,
>;

fn connect_keyboard(
    requests: KeyboardRequests,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, phase, state, axe, device, result) in &requests {
        if *phase != Phase::Keyboard
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if result.is_some() {
            commands.entity(entity).insert(Phase::Stream);
            continue;
        }
        let axe = Axe::at(axe.path.clone());
        let device = SimulatorDevice::from(device);
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                SimulatorKeyboard::start(&axe, &device)
                    .map_err(|error| format!("could not start simulator keyboard: {error}"))
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type StreamRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static OperationState,
        &'static AttemptAxe,
        &'static AttemptDevice,
        &'static Pixels,
        Option<&'static StreamServer>,
    ),
    Attaching,
>;

fn start_stream(requests: StreamRequests, wake: Option<Res<JobWake>>, mut commands: Commands) {
    for (entity, phase, state, axe, device, pixels, result) in &requests {
        if *phase != Phase::Stream
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        if result.is_some() {
            commands.entity(entity).insert(Phase::Complete);
            continue;
        }
        let axe = Axe::at(axe.path.clone());
        let device = SimulatorDevice::from(device);
        let pixels = pixels.0;
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::spawn(
            async move {
                StreamServer::new(&axe, device, pixels)
                    .map_err(|error| format!("could not serve the simulator stream: {error}"))
            },
            wake,
        );
        commands.entity(entity).insert((Busy, task));
    }
}

type Finished<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static AttachedRoute,
        &'static OperationState,
        &'static OperationTarget,
        &'static AttemptAxe,
        &'static AttemptDevice,
        &'static Points,
        &'static Pixels,
        &'static HidBroker,
        &'static SimulatorClipboard,
        &'static SimulatorKeyboard,
        &'static StreamServer,
    ),
    Attaching,
>;

fn finish(
    requests: Finished,
    views: Query<(&PageMetadata, &EntityTarget<Attempt>), With<PageReady>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (
        entity,
        phase,
        route,
        state,
        target,
        axe,
        device,
        points,
        pixels,
        _hid,
        _clipboard,
        _keyboard,
        stream,
    ) in &requests
    {
        if *phase != Phase::Complete
            || !matches!(state, OperationState::Pending | OperationState::Running)
        {
            continue;
        }
        let view = target.entity();
        let Ok((metadata, target)) = views.get(view) else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if vmux_ecs::EntityTargetOps(*target).entity() != entity
            || SimulatorRoute::try_from(metadata.url.as_str())
                .ok()
                .as_ref()
                != Some(&route.0)
        {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        commands.entity(entity).move_components::<(
            HidBroker,
            SimulatorClipboard,
            SimulatorKeyboard,
            StreamServer,
        )>(view);
        tracing::info!("mirroring {} on loopback port {}", device.name, stream.port);
        let mut view = commands.entity(view);
        view.remove::<EntityTarget<Attempt>>().insert((
            Axe::at(axe.path.clone()),
            SimulatorDevice::from(device),
            DeviceTouchSession::default(),
        ));
        if let Some((width, height)) = points.0 {
            view.insert(DevicePoints(width, height));
        }
        if let Some((width, height)) = pixels.0 {
            view.insert(DevicePixels(width, height));
        }
        commands.trigger(OperationCompleted {
            entity,
            result: Ok(()),
        });
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}
