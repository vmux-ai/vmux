#[cfg(feature = "host")]
pub use host::{AgentRenameProfile, ProfileSwitchRequested, TeamPlugin};
pub use roster::{Members, RepublishTeam, RosterPlugin, Team};
#[cfg(feature = "host")]
pub use tool::TeamToolPlugin;

#[cfg(feature = "host")]
#[vmux_manifest::manifest]
pub(crate) struct Feature;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod host;

#[cfg(feature = "host")]
mod cloud;

mod projection;
pub mod roster;
#[cfg(feature = "host")]
mod tool;
