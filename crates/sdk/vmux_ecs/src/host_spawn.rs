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
