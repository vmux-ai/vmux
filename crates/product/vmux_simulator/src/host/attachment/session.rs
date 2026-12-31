use super::super::device::{AccessibilityTree, Axe, PngHeader, SimulatorDevice};
use super::super::input::{DeviceTouchSession, HidBroker, SimulatorClipboard, SimulatorKeyboard};
use super::super::media_jobs::MAX_MEDIA_READ_BYTES;
use super::super::stream::StreamServer;
use super::super::{DevicePixels, DevicePoints};
use super::{
    AttachedRoute, Attempt, AttemptAxe, AttemptDevice, Busy, Failure, NativeTask, Phase, Pixels,
    Points, SessionSet,
};
use crate::platform::HidBrokerStarted;
use crate::storage::axe::{AxeDescribeUiFn, AxeProcess, AxeScreenshot};
use crate::url::SimulatorRoute;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::env;
use std::process;
use vmux_ecs::page::PageReady;
use vmux_ecs::{
    AsyncRuntime, EntityTarget, JobWake, OperationCompleted, OperationState, OperationTarget,
    PageMetadata,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SessionStage {
    Measure,
    Connect,
    Finalize,
}

pub(super) struct AttachmentSessionPlugin;

impl Plugin for AttachmentSessionPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                SessionStage::Measure,
                SessionStage::Connect,
                SessionStage::Finalize,
            )
                .chain()
                .in_set(SessionSet),
        )
        .add_systems(
            Update,
            (read_points, read_pixels)
                .chain()
                .in_set(SessionStage::Measure),
        )
        .add_systems(
            Update,
            (connect_hid, connect_clipboard, connect_keyboard)
                .chain()
                .in_set(SessionStage::Connect),
        )
        .add_systems(
            Update,
            (start_stream, finish)
                .chain()
                .in_set(SessionStage::Finalize),
        );
    }
}

fn read_points(
    requests: Populated<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptAxe,
            &AttemptDevice,
            Option<&Points>,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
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
        let task = NativeTask::from((
            async move {
                let points = AxeDescribeUiFn::from(AxeProcess(&axe))(&udid)
                    .and_then(|stdout| Option::<(f32, f32)>::from(AccessibilityTree(&stdout)));
                Ok(Points(points))
            },
            wake,
        ));
        commands.entity(entity).insert((Busy, task));
    }
}

fn read_pixels(
    requests: Populated<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptAxe,
            &AttemptDevice,
            Option<&Pixels>,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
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
        let task = NativeTask::from((
            async move {
                let temp = env::temp_dir().join(format!(
                    "vmux-simulator-{}-{}.png",
                    process::id(),
                    uuid::Uuid::new_v4().simple()
                ));
                let pixels = Option::<Vec<u8>>::from(AxeScreenshot {
                    axe: &axe,
                    udid: &udid,
                    output: &temp,
                    max_bytes: MAX_MEDIA_READ_BYTES,
                    remove_after: true,
                })
                .and_then(|bytes| Option::<(u32, u32)>::from(PngHeader(&bytes)));
                Ok(Pixels(pixels))
            },
            wake,
        ));
        commands.entity(entity).insert((Busy, task));
    }
}

fn connect_hid(
    requests: Populated<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptAxe,
            &AttemptDevice,
            Option<&HidBroker>,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
    runtime: Res<AsyncRuntime>,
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
        let task = NativeTask::from((
            async move {
                HidBrokerStarted::try_from((&handle, axe_path, udid))
                    .map(|started| HidBroker { sender: started.0 })
                    .map_err(|error| format!("could not start simulator input: {error}"))
            },
            wake,
        ));
        commands.entity(entity).insert((Busy, task));
    }
}

fn connect_clipboard(
    requests: Populated<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptAxe,
            &AttemptDevice,
            Option<&SimulatorClipboard>,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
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
        let axe = Axe {
            path: axe.path.clone(),
        };
        let device = SimulatorDevice::from(device);
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::from((
            async move {
                SimulatorClipboard::try_from((&axe, &device))
                    .map_err(|error| format!("could not start simulator clipboard: {error}"))
            },
            wake,
        ));
        commands.entity(entity).insert((Busy, task));
    }
}

fn connect_keyboard(
    requests: Populated<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptAxe,
            &AttemptDevice,
            Option<&SimulatorKeyboard>,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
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
        let axe = Axe {
            path: axe.path.clone(),
        };
        let device = SimulatorDevice::from(device);
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::from((
            async move {
                SimulatorKeyboard::try_from((&axe, &device))
                    .map_err(|error| format!("could not start simulator keyboard: {error}"))
            },
            wake,
        ));
        commands.entity(entity).insert((Busy, task));
    }
}

fn start_stream(
    requests: Populated<
        (
            Entity,
            &Phase,
            &OperationState,
            &AttemptAxe,
            &AttemptDevice,
            &Pixels,
            Option<&StreamServer>,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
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
        let axe = Axe {
            path: axe.path.clone(),
        };
        let device = SimulatorDevice::from(device);
        let pixels = pixels.0;
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = NativeTask::from((
            async move {
                StreamServer::try_from((&axe, device, pixels))
                    .map_err(|error| format!("could not serve the simulator stream: {error}"))
            },
            wake,
        ));
        commands.entity(entity).insert((Busy, task));
    }
}

fn finish(
    requests: Populated<
        (
            Entity,
            &Phase,
            &AttachedRoute,
            &OperationState,
            &OperationTarget,
            &AttemptAxe,
            &AttemptDevice,
            &Points,
            &Pixels,
            &HidBroker,
            &SimulatorClipboard,
            &SimulatorKeyboard,
            &StreamServer,
        ),
        (With<Attempt>, Without<Busy>, Without<Failure>),
    >,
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
        if Entity::from(*target) != entity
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
            Axe {
                path: axe.path.clone(),
            },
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
