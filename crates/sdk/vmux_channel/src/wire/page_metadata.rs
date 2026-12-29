#[cfg(feature = "bevy")]
use bevy_ecs::component::Component;
#[cfg(feature = "bevy")]
use bevy_ecs::reflect::ReflectComponent;
#[cfg(feature = "bevy")]
use bevy_reflect::{Reflect, std_traits::ReflectDefault};

use super::PageIcon;

#[cfg_attr(feature = "bevy", derive(Component, Reflect))]
#[cfg_attr(feature = "bevy", reflect(Component, Default))]
#[cfg_attr(feature = "bevy", type_path = "vmux_header::system")]
#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct PageMetadata {
    pub title: String,
    pub url: String,
    pub icon: PageIcon,
    pub bg_color: Option<String>,
}

#[cfg_attr(feature = "bevy", derive(Component))]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageIdentity {
    pub title: Option<String>,
    pub icon: Option<PageIcon>,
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
