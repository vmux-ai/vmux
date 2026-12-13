use bevy_ecs::prelude::Resource;

pub(crate) use crate::driver::highlight::{Highlighter, LoadError};

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HighlightScheme {
    pub(crate) dark: bool,
}

impl Default for HighlightScheme {
    fn default() -> Self {
        Self { dark: true }
    }
}
