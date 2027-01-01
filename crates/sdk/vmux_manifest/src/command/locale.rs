use bevy_ecs::prelude::Component;
use vmux_i18n::Locale;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedLocale(pub Locale);
