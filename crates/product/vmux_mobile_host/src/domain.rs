use bevy_app::{App as BevyApp, Plugin, PreUpdate};
use bevy_ecs::schedule::IntoScheduleConfigs;

use crate::{
    AdmitSet, CollectSet, DecideSet, InvalidateSet, MaterializeSet, ProjectSet, SubmitSet, actions,
    catalog, connection, presentation, runtime, session, stream,
};

pub(crate) struct MobileDomainPlugin;

impl Plugin for MobileDomainPlugin {
    fn build(&self, app: &mut BevyApp) {
        if !app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>() {
            app.add_plugins(vmux_ecs::PrimitivesPlugin);
        }
        if !app.is_plugin_added::<vmux_ecs::OperationPlugin>() {
            app.add_plugins(vmux_ecs::OperationPlugin);
        }
        app.configure_sets(
            PreUpdate,
            (
                AdmitSet,
                InvalidateSet,
                CollectSet,
                MaterializeSet,
                DecideSet,
                SubmitSet,
                ProjectSet,
            )
                .chain(),
        )
        .add_plugins((
            runtime::RuntimePlugin,
            connection::MobileConnectionPlugin,
            catalog::MobileCatalogPlugin,
            session::MobileSessionPlugin,
            stream::MobileStreamPlugin,
            actions::MobileActionsPlugin,
            presentation::MobilePresentationPlugin,
        ));
    }
}
