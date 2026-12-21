#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use host::{AgentRenameProfile, ProfileSwitchRequested, TeamPlugin};
pub use roster::{Members, RepublishTeam, RosterPlugin, Team};
#[cfg(all(feature = "host", not(target_os = "ios")))]
pub use tool::TeamToolPlugin;

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub(crate) struct Feature;

#[cfg(all(
    feature = "ui",
    feature = "host",
    any(target_os = "ios", target_os = "macos")
))]
pub mod ui;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod cloud;

mod projection;
pub mod roster;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod tool;
