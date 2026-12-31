use bevy_ecs::prelude::*;
use bevy_ecs::reflect::ReflectComponent;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
#[cfg(feature = "records")]
use vmux_ecs::record::{Format, ReflectStored};

#[derive(Component, Reflect, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "records", reflect(Stored, @Format::from(("directory", 1))))]
#[type_path = "vmux_ecs::profile_identity"]
pub struct ProfileId(pub String);

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ProfileLabel;
