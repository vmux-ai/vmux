use bevy_ecs::prelude::Component;
use vmux_i18n::Locale;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ResolvedLocale(pub Locale);

impl Default for ResolvedLocale {
    fn default() -> Self {
        Self(Locale::preferred())
    }
}
