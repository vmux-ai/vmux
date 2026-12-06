use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use moonshine_save::prelude::Save;

#[derive(Component, Default, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_acp"]
#[vmux_api::string_id]
pub struct AcpSessionId(pub String);
