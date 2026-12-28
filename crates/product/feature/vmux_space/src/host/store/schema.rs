use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::TypeRegistry;
use bevy_world_serialization::WorldFilter;
use moonshine_save::prelude::Save;
use vmux_contract::layout::{
    SideSheetSectionsExpanded, Space, SpaceId, SpaceProfile, Stack, SynchronizePanes, Tab,
    TabCustomName, TabDirDecided, WindowGeometry,
};
use vmux_contract::store::WorkspaceStore;
use vmux_contract::workspace::{TabWorkspace, TabWorktree};
use vmux_ecs::{CreatedAt, PageMetadata};
use vmux_store::{TrackDomainPlugin, With};

use crate::platform::{StoreText, WrittenStoreFile};

pub(super) const STORE_SCHEMA_VERSION: u32 = 4;

pub(super) struct SchemaPlugin;

impl Plugin for SchemaPlugin {
    fn build(&self, app: &mut App) {
        let _ = app.try_register_required_components::<Stack, Save>();
        let _ = app.try_register_required_components::<SynchronizePanes, Save>();
        let _ = app.try_register_required_components::<Tab, Save>();
        let _ = app.try_register_required_components::<TabDirDecided, Save>();
        let _ = app.try_register_required_components::<TabCustomName, Save>();
        let _ = app.try_register_required_components::<SpaceProfile, Save>();
        let _ = app.try_register_required_components::<Space, Save>();
        let _ = app.try_register_required_components::<SpaceId, Save>();
        let _ = app.try_register_required_components::<SideSheetSectionsExpanded, Save>();
        let _ = app.try_register_required_components::<WindowGeometry, Save>();
        let _ = app.try_register_required_components::<TabWorkspace, Save>();
        let _ = app.try_register_required_components::<TabWorktree, Save>();
        app.add_plugins((
            vmux_store::SchemaPlugin::<PageStore>::default(),
            TrackDomainPlugin::<WorkspaceStore, With<Save>, Save>::default(),
        ));
    }
}

#[vmux_store::store(domain = WorkspaceStore, track;
    PageMetadata,
    vmux_contract::WorkspaceKind,
    vmux_ecs::Cwd,
    vmux_ecs::Description,
    vmux_ecs::CollectionView,
    CreatedAt,
    vmux_ecs::LastActivatedAt,
    vmux_ecs::ArchivedAt,
    vmux_ecs::Order,
)]
struct PageStore;

#[derive(Component)]
pub(super) struct SnapshotFilter {
    pub(super) components: WorldFilter,
}

pub(super) struct WorkspaceStoreSource<'a>(pub(super) &'a str);

impl WorkspaceStoreSource<'_> {
    pub(super) fn normalize_if_needed(path: &Path) {
        let Ok(StoreText(body)) = StoreText::try_from(path) else {
            return;
        };
        let Some(normalized) = WorkspaceStoreSource(&body).without_resources() else {
            return;
        };
        if let Err(error) = WrittenStoreFile::try_from((path, normalized.as_str())) {
            tracing::warn!(
                "Failed to remove legacy workspace resources from {:?}: {error}",
                path
            );
        } else {
            tracing::info!("Removed legacy workspace resources from {:?}", path);
        }
    }

    pub(super) fn without_resources(&self) -> Option<String> {
        let marker = self.0.find("resources:")? + "resources:".len();
        let open = marker + self.0.get(marker..)?.find('{')?;
        let close = self.matching_brace(open)?;
        if self.0.get(open + 1..close)?.trim().is_empty() {
            return None;
        }
        let mut normalized = self.0.to_string();
        normalized.replace_range(open + 1..close, "");
        Some(normalized)
    }

    fn matching_brace(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut quoted = false;
        let mut escaped = false;
        for (offset, character) in self.0.get(open..)?.char_indices() {
            if quoted {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    quoted = false;
                }
                continue;
            }
            match character {
                '"' => quoted = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(open + offset);
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub(super) fn has_unregistered_types(body: &str, registry: &TypeRegistry) -> bool {
        Self::component_type_path_keys(body).any(|path| registry.get_with_type_path(path).is_none())
    }

    fn component_type_path_keys(body: &str) -> impl Iterator<Item = &str> {
        body.lines().filter_map(|line| {
            let rest = line.trim_start().strip_prefix('"')?;
            let (key, after) = rest.split_once('"')?;
            if key.contains("::") && after.trim_start().starts_with(':') {
                Some(key)
            } else {
                None
            }
        })
    }
}
