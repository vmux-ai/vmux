use bevy_app::{App as BevyApp, Plugin, PreUpdate};
use bevy_ecs::schedule::IntoScheduleConfigs;
use vmux_ui::nav::NavigationPlugin;

use crate::client::presentation::MobileScreenRoute;
use crate::client::{
    AdmitSet, CollectSet, DecideSet, InvalidateSet, MaterializeAdoptSet, MaterializeCatalogSet,
    MaterializeSet, ProjectSet, SubmitSet, actions, catalog, connection, presentation, runtime,
    session, stream,
};

pub struct RemoteClientDomainPlugin;

impl Plugin for RemoteClientDomainPlugin {
    fn build(&self, app: &mut BevyApp) {
        if !app.is_plugin_added::<vmux_ecs::PrimitivesPlugin>() {
            app.add_plugins(vmux_ecs::PrimitivesPlugin);
        }
        if !app.is_plugin_added::<vmux_ecs::OperationPlugin>() {
            app.add_plugins(vmux_ecs::OperationPlugin);
        }
        if !app.is_plugin_added::<NavigationPlugin<MobileScreenRoute>>() {
            app.add_plugins(NavigationPlugin::<MobileScreenRoute>::default());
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
        .configure_sets(
            PreUpdate,
            (
                connection::ConnectionInvalidateSet,
                session::SessionInvalidateSet,
            )
                .chain()
                .in_set(InvalidateSet),
        )
        .configure_sets(
            PreUpdate,
            (MaterializeAdoptSet, MaterializeCatalogSet)
                .chain()
                .in_set(MaterializeSet),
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
