#![allow(non_snake_case)]

#[cfg(feature = "host")]
pub use host::StartPlugin;
#[cfg(feature = "host")]
pub use vmux_contract::launcher::{StartInlineTransition, StartInlineTransitionView};

#[cfg(feature = "host")]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

pub mod event;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod host;

#[cfg(feature = "host")]
mod branches;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod tab_gather;

#[cfg(feature = "host")]
mod workspace;

pub mod roster;
