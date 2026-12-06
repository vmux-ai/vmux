use bevy::prelude::Resource;

pub(crate) use crate::driver::highlight::{Highlighter, LoadError};

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HighlightScheme {
    dark: bool,
}

impl Default for HighlightScheme {
    fn default() -> Self {
        Self { dark: true }
    }
}

impl HighlightScheme {
    pub(crate) fn is_dark(&self) -> bool {
        self.dark
    }

    pub(crate) fn set_dark(&mut self, dark: bool) -> bool {
        let changed = self.dark != dark;
        self.dark = dark;
        changed
    }
}
