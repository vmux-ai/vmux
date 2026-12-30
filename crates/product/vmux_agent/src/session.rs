use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_store::Save;

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_agent"]
#[vmux_api::string_id]
pub struct AcpSessionId(pub String);
