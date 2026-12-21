use bevy::prelude::*;

#[derive(Component)]
pub struct InfrastructureWebview;

#[derive(Component)]
pub struct RetiredInfrastructureWebview(pub Entity);

impl RetiredInfrastructureWebview {
    pub fn new(entity: Entity) -> Self {
        Self(entity)
    }
}

#[derive(Component)]
pub struct PopupWebview;
