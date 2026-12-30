#![allow(non_snake_case)]

#[cfg(feature = "host")]
pub use host::StartPlugin;
#[cfg(feature = "host")]
pub use vmux_contract::launcher::{StartInlineTransition, StartInlineTransitionView};

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

pub mod event;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod host;

#[cfg(feature = "host")]
mod branches;

#[cfg(feature = "host")]
mod sync;

#[cfg(feature = "host")]
mod workspace;

pub mod roster;
