use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::record::{self, RecordPlugin};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_job::JobSet;
use vmux_manifest::manifest::ManifestPlugin;

#[derive(Clone, Copy, Debug)]
pub struct AccountPlugin {
    pub local: bool,
    pub release_flags: bool,
    pub cloud: bool,
    pub profile_binding: bool,
    pub feature_flags: bool,
}

impl Default for AccountPlugin {
    fn default() -> Self {
        Self {
            local: true,
            release_flags: true,
            cloud: true,
            profile_binding: true,
            feature_flags: true,
        }
    }
}

impl AccountPlugin {
    pub const fn core() -> Self {
        Self {
            local: false,
            release_flags: false,
            cloud: false,
            profile_binding: false,
            feature_flags: false,
        }
    }
}

impl bevy_app::Plugin for AccountPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::flag_registry::FlagRegistryPlugin,
            ManifestPlugin::new(crate::Feature::MANIFEST),
            RecordPlugin,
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
                record::Set::Restore,
                Set::Adopt,
                Set::Prepare,
                record::Set::Detect,
                record::Set::Capture,
                Set::Write,
                Set::Dispatch,
                Set::Apply,
                record::Set::Confirm,
                Set::Reply,
                Set::Publish,
            )
                .chain()
                .in_set(DomainSet::Domain),
        );
        #[cfg(feature = "local")]
        if self.local {
            app.add_plugins(crate::local::LocalPlugin);
        }
        #[cfg(feature = "release-flags")]
        if self.release_flags {
            app.add_plugins(crate::flags::ReleaseFlagsPlugin);
        }
        #[cfg(feature = "cloud")]
        if self.cloud {
            app.add_plugins(crate::cloud::AccountCloudPlugin);
        }
        #[cfg(all(feature = "profile-binding", not(target_os = "ios")))]
        if self.profile_binding {
            app.add_plugins(crate::ProfileBindingPlugin);
        }
        #[cfg(feature = "tool")]
        app.add_plugins(crate::FlagToolPlugin);
        #[cfg(feature = "settings-flags")]
        app.add_plugins(crate::SettingsFlagsPlugin);
        #[cfg(feature = "feature-flags")]
        if self.feature_flags {
            app.add_plugins(crate::flags::FeatureFlagsPlugin);
            #[cfg(not(target_os = "ios"))]
            if app.is_plugin_added::<vmux_flag::RuntimePlugin>() {
                app.add_plugins(crate::feature_flags::FeatureHostPlugin);
            }
        }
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
