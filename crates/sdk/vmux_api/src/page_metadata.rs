#[cfg(bevy_linked)]
use bevy_ecs::component::Component;
#[cfg(bevy_linked)]
use bevy_ecs::reflect::ReflectComponent;
#[cfg(bevy_linked)]
use bevy_reflect::{Reflect, std_traits::ReflectDefault};

#[cfg_attr(bevy_linked, derive(Component, Reflect))]
#[cfg_attr(bevy_linked, reflect(Component, Default))]
#[cfg_attr(bevy_linked, type_path = "vmux_header::system")]
#[vmux_api::contract(Default, Eq)]
pub struct PageMetadata {
    pub title: String,
    pub url: String,
    pub icon: crate::PageIcon,
    pub bg_color: Option<String>,
}

#[cfg_attr(bevy_linked, derive(Component))]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageIdentity {
    pub title: Option<String>,
    pub icon: Option<crate::PageIcon>,
}

impl From<String> for PageIdentity {
    fn from(title: String) -> Self {
        Self {
            title: Some(title),
            icon: None,
        }
    }
}

impl From<&str> for PageIdentity {
    fn from(title: &str) -> Self {
        Self::from(title.to_string())
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ActiveTask {
    pub name: String,
    pub description: String,
    pub stage: String,
    pub stage_name: String,
    pub runtime: String,
}
