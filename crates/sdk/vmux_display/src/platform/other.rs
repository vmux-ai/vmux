use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter, Res, on_message};

use crate::backend::DisplayBackend;
use crate::components::RefreshDisplaysRequest;
use crate::{DisplaySnapshotsSampled, DisplayStage};

pub(crate) struct PlatformDisplayPlugin;

impl Plugin for PlatformDisplayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, sample_native.in_set(DisplayStage::Sample))
            .add_systems(
                Update,
                sample_native
                    .in_set(DisplayStage::Sample)
                    .run_if(on_message::<RefreshDisplaysRequest>),
            );
    }
}

fn sample_native(
    backend: Res<DisplayBackend>,
    mut sampled: MessageWriter<DisplaySnapshotsSampled>,
) {
    if matches!(backend.as_ref(), DisplayBackend::Native) {
        sampled.write(DisplaySnapshotsSampled(Vec::new()));
    }
}
