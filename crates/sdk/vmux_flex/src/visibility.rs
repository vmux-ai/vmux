use bevy_ecs::prelude::*;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
}

impl Visibility {
    pub fn hidden(hidden: bool) -> Self {
        if hidden { Self::Hidden } else { Self::Visible }
    }
}

pub struct VisibilityOps(pub Visibility);

impl VisibilityOps {
    pub fn is_hidden(self) -> bool {
        matches!(self.0, Visibility::Hidden)
    }
}
