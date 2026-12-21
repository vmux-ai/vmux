use std::fmt::Write;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::page_backend::PageDocRevision;

#[derive(Component)]
pub(super) struct NavigationSnapshotResponseRoute {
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

#[derive(SystemParam)]
pub(super) struct SnapshotRouteQueries<'w, 's> {
    routes: Query<
        'w,
        's,
        (
            Entity,
            &'static SnapshotResponseRoute,
            Option<&'static SnapshotRouteTarget>,
        ),
    >,
    navigation: Query<
        'w,
        's,
        (
            Entity,
            &'static NavigationSnapshotResponseRoute,
            Option<&'static SnapshotRouteTarget>,
        ),
    >,
    scroll: Query<
        'w,
        's,
        (
            Entity,
            &'static crate::scroll::ScrollSnapshotResponseRoute,
            Option<&'static SnapshotRouteTarget>,
        ),
    >,
    interact: Query<
        'w,
        's,
        (
            Entity,
            &'static crate::scroll::InteractSnapshotResponseRoute,
            Option<&'static SnapshotRouteTarget>,
        ),
    >,
    pub(super) revisions: Query<'w, 's, &'static PageDocRevision>,
    metadata: Query<
        'w,
        's,
        (
            Option<&'static vmux_ecs::PageMetadata>,
            Option<&'static ChildOf>,
        ),
    >,
    stack_meta: Query<'w, 's, &'static vmux_ecs::PageMetadata>,
}

impl SnapshotRouteQueries<'_, '_> {
    pub(super) fn find(
        &self,
        request_id: [u8; 16],
        webview: Entity,
        doc_revision: PageDocRevision,
    ) -> Option<(u8, Entity, bool)> {
        let matches = |t: Option<&SnapshotRouteTarget>| {
            t.is_none_or(|t| t.webview == webview && t.doc_revision == doc_revision)
        };
        if let Some((entity, _, target)) = self
            .navigation
            .iter()
            .find(|(_, r, t)| r.request_id == request_id && matches(*t))
        {
            return Some((0, entity, target.is_some_and(|t| t.explicit_target)));
        }
        if let Some((entity, _, target)) = self
            .scroll
            .iter()
            .find(|(_, r, t)| r.request_id == request_id && matches(*t))
        {
            return Some((1, entity, target.is_some_and(|t| t.explicit_target)));
        }
        if let Some((entity, _, target)) = self
            .interact
            .iter()
            .find(|(_, r, t)| r.request_id == request_id && matches(*t))
        {
            return Some((2, entity, target.is_some_and(|t| t.explicit_target)));
        }
        self.routes
            .iter()
            .find(|(_, r, t)| r.request_id == request_id && matches(*t))
            .map(|(entity, _, target)| (3, entity, target.is_some_and(|t| t.explicit_target)))
    }

    pub(super) fn native_vmux_fallback(&self, webview: Entity) -> Option<String> {
        let (own, parent) = self.metadata.get(webview).ok()?;
        let meta = own
            .or_else(|| self.stack_meta.get(parent?.parent()).ok())
            .filter(|m| vmux_api::VmuxRoute::parse(&m.url).is_some())?;
        Some(serde_json::json!({ "url": meta.url, "title": meta.title }).to_string())
    }
}
