use super::{Disabled, TogglePlugin};
use crate::{Collapsed, Pin};

#[vmux_ecs::plugin(
    types(Pin, Collapsed, Disabled),
    requires(TogglePlugin<Pin>, TogglePlugin<Collapsed>, TogglePlugin<Disabled>),
)]
pub struct TogglesPlugin;
