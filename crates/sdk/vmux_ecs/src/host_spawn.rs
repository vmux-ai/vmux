use bevy_ecs::prelude::Component;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostSpawnRoute {
    pub kind: HostSpawnRouteKind,
    pub target: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostSpawnRouteKind {
    Page,
    Subtree,
    Scheme,
}

impl HostSpawnRoute {
    pub const fn page(url: &'static str) -> Self {
        Self {
            kind: HostSpawnRouteKind::Page,
            target: url,
        }
    }

    pub const fn subtree(url: &'static str) -> Self {
        Self {
            kind: HostSpawnRouteKind::Subtree,
            target: url,
        }
    }

    pub const fn scheme(scheme: &'static str) -> Self {
        Self {
            kind: HostSpawnRouteKind::Scheme,
            target: scheme,
        }
    }
}
