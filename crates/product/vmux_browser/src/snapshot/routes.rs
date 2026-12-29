use std::fmt::Write;

use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_contract::browser::{
    BrowserInteractResponse, BrowserScrollResponse, BrowserSnapshotResponse,
    NavigationSnapshotReply,
};

use crate::page_backend::PageDocRevision;
use crate::scroll::{InteractSnapshotResponseRoute, ScrollSnapshotResponseRoute};

#[derive(Component)]
pub(super) struct NavigationSnapshotRoute {
    pub(super) request_id: [u8; 16],
}

#[derive(Component, Clone, Copy)]
pub(super) struct SnapshotResponseRoute {
    pub(super) request_id: [u8; 16],
}

impl From<SnapshotResponseRoute> for String {
    fn from(route: SnapshotResponseRoute) -> Self {
        let mut out = String::with_capacity(32);
        for byte in route.request_id {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }
}

impl TryFrom<&str> for SnapshotResponseRoute {
    type Error = ();

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.len() != 32 || !value.is_ascii() {
            return Err(());
        }
        let mut bytes = [0u8; 16];
        for (index, slot) in bytes.iter_mut().enumerate() {
            let pair = value.get(index * 2..index * 2 + 2).ok_or(())?;
            *slot = u8::from_str_radix(pair, 16).map_err(|_| ())?;
        }
        Ok(Self { request_id: bytes })
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct SnapshotRouteTarget {
    pub(super) webview: Entity,
    pub(super) doc_revision: PageDocRevision,
    pub(super) explicit_target: bool,
}

#[derive(QueryData)]
pub(super) struct SnapshotRouteEntry {
    pub(super) entity: Entity,
    pub(super) response: Option<&'static SnapshotResponseRoute>,
    pub(super) navigation: Option<&'static NavigationSnapshotRoute>,
    pub(super) scroll: Option<&'static ScrollSnapshotResponseRoute>,
    pub(super) interact: Option<&'static InteractSnapshotResponseRoute>,
    pub(super) target: Option<&'static SnapshotRouteTarget>,
}

#[derive(QueryFilter)]
pub(super) struct AnySnapshotRoute {
    _route: Or<(
        With<SnapshotResponseRoute>,
        With<NavigationSnapshotRoute>,
        With<ScrollSnapshotResponseRoute>,
        With<InteractSnapshotResponseRoute>,
    )>,
}

pub(super) struct SnapshotRouteReply {
    pub(super) kind: u8,
    pub(super) request_id: [u8; 16],
    pub(super) result: Result<String, String>,
}

impl Command for SnapshotRouteReply {
    type Out = ();

    fn apply(self, world: &mut World) {
        match self.kind {
            0 => {
                world.write_message(NavigationSnapshotReply {
                    request_id: self.request_id,
                    result: self.result,
                });
            }
            1 => {
                world.write_message(BrowserScrollResponse {
                    request_id: self.request_id,
                    result: self.result,
                });
            }
            2 => {
                world.write_message(BrowserInteractResponse {
                    request_id: self.request_id,
                    result: self.result,
                });
            }
            _ => {
                world.write_message(BrowserSnapshotResponse {
                    request_id: self.request_id,
                    result: self.result,
                });
            }
        }
    }
}
