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
        app.add_message::<vmux_contract::launcher::Roster>()
            .add_message::<vmux_contract::launcher::RepublishLauncher>()
            .add_message::<vmux_contract::team::Members>()
            .add_message::<vmux_contract::team::RepublishTeam>()
            .add_plugins((
                vmux_ecs::time::TimePlugin,
                vmux_ecs::PrimitivesPlugin,
                vmux_ecs::OperationPlugin,
                NavigationPlugin::<MobileScreenRoute>::default(),
            ))
            .configure_sets(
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
