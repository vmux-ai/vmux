#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(all(host, feature = "host"))]
pub use host::{AgentRenameProfile, ProfileSwitchRequested, TeamPlugin};
pub use roster::{Members, RepublishTeam, RosterPlugin, Team};
#[cfg(all(host, feature = "host"))]
pub use tool::TeamToolPlugin;

#[cfg(feature = "host")]
pub(crate) struct Feature;

#[cfg(feature = "host")]
impl vmux_feature::manifest::FeatureManifestSource for Feature {
    const SOURCE: &'static str = include_str!("feature.ron");
}

#[cfg(all(ui, feature = "host"))]
pub mod ui;

#[cfg(all(host, feature = "host"))]
mod host;

#[cfg(all(host, feature = "host"))]
mod cloud;

mod projection;
pub mod roster;
#[cfg(all(host, feature = "host"))]
mod tool;
