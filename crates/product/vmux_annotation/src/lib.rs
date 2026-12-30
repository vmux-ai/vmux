#![cfg_attr(feature = "ui", allow(non_snake_case))]

#[cfg(feature = "host")]
pub use host::{
    ActiveAnnotationSpace, AnnotationPlugin, AnnotationToolPlugin, AnnotationViewportInset,
};
#[cfg(feature = "ui")]
pub use ui::{AnnotationOverlay, AnnotationTray};

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;
