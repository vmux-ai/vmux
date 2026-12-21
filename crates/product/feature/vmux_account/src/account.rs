use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_job::JobSet;

pub struct AccountPlugin;

impl bevy_app::Plugin for AccountPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "cloud")]
        app.add_plugins(vmux_feature::manifest::FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<vmux_ecs::record::RecordPlugin>() {
            app.add_plugins(vmux_ecs::record::RecordPlugin);
        }
        if !app.is_plugin_added::<vmux_ecs::OperationPlugin>() {
            app.add_plugins(vmux_ecs::OperationPlugin);
        }
        app.add_plugins((
            PipelinePlugin,
            crate::catalog::CatalogPlugin,
            crate::mutations::MutationsPlugin,
            crate::connection::ConnectionPlugin,
        ))
        .configure_sets(
            Update,
            (
                Set::Receive.after(JobSet::Apply),
                Set::Seed,
                vmux_ecs::record::Set::Restore,
                Set::Adopt,
                Set::Prepare,
                vmux_ecs::record::Set::Detect,
                vmux_ecs::record::Set::Capture,
                Set::Write,
                Set::Dispatch,
                Set::Apply,
                vmux_ecs::record::Set::Confirm,
                Set::Reply,
                Set::Publish,
            )
                .chain()
                .in_set(DomainSet::Domain),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Receive,
    Seed,
    Adopt,
    Prepare,
    Write,
    Dispatch,
    Apply,
    Reply,
    Publish,
}

#[cfg(all(test, feature = "local"))]
mod tests;
