use std::env;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_api::extension::ExtensionsUiState;
use vmux_path::BoundedRegular;

use crate::filesystem::{FileStore, LegacyPackageMigration, SourceDir, WriteLoadedIds};
use crate::match_pattern::ExtensionMatchPattern;
use crate::{Evidence, ExtensionManifest, PreparedEvidence, ProjectedExtensionsUiState, snapshot};

use super::bridge::{BridgeAuthorization, BridgeRegistration};
use super::runtime::{self, PrepareRuntimeRequest, PreparedRuntime};
use super::service_worker_cache::{ReconcileServiceWorkerCache, ServiceWorkerCache};

#[derive(Component, Clone, Debug, Default)]
pub struct PreparedExtensions(pub Vec<PreparedRuntime>);

impl From<(&PreparedRuntime, Option<&str>)> for BridgeRegistration {
    fn from((runtime, conformance): (&PreparedRuntime, Option<&str>)) -> Self {
        let mut host_permissions = Vec::new();
        for pattern in &runtime.granted_host_permissions {
            match ExtensionMatchPattern::try_from(pattern.as_str()) {
                Ok(pattern) => host_permissions.push(pattern),
                Err(error) => {
                    bevy_log::warn!(
                        "ignoring invalid stored host permission for extension {}: {error}",
                        runtime.extension_id
                    );
                }
            }
        }
        Self {
            extension_id: runtime.extension_id.clone(),
            authorization: BridgeAuthorization {
                permissions: runtime.granted_permissions.iter().cloned().collect(),
                host_permissions,
                conformance: conformance == Some(runtime.extension_id.as_str()),
            },
        }
    }
}

pub(crate) struct PreparedRuntimeSnapshot<'a> {
    pub(crate) runtimes: Option<&'a [PreparedRuntime]>,
    pub(crate) index: &'a snapshot::Index,
    pub(crate) profile: &'a str,
    pub(crate) loaded: &'a [String],
}

impl From<PreparedRuntimeSnapshot<'_>> for ExtensionsUiState {
    fn from(input: PreparedRuntimeSnapshot<'_>) -> Self {
        let mut state =
            ProjectedExtensionsUiState::from((input.index, input.profile, input.loaded)).0;
        let Some(runtimes) = input.runtimes else {
            return state;
        };
        for entry in &input.index.entries {
            if !entry
                .profile_enabled
                .get(input.profile)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            let Some(runtime) = runtimes
                .iter()
                .find(|runtime| runtime.extension_id == entry.id)
            else {
                state.pending = true;
                continue;
            };
            let grants = entry
                .approved_grants
                .get(input.profile)
                .cloned()
                .unwrap_or_default();
            if runtime.source_hash != entry.source_hash
                || runtime.granted_permissions != grants.permissions
                || runtime.granted_host_permissions != grants.host_permissions
            {
                state.pending = true;
            }
        }
        state
    }
}

pub(crate) struct PreparedRuntimeLoader<'a>(pub(super) &'a snapshot::Index);

pub(super) struct LoadedPreparedRuntimes {
    pub(super) extensions: PreparedExtensions,
    pub(super) evidence: PreparedEvidence,
}

struct PreparedEntries {
    runtimes: Vec<PreparedRuntime>,
    evidence: PreparedEvidence,
}

struct PrepareEntriesRequest<'a, F> {
    profile: &'a str,
    entries: &'a [snapshot::ExtEntry],
    prepare: F,
}

impl<F> TryFrom<PrepareEntriesRequest<'_, F>> for PreparedEntries
where
    F: FnMut(&snapshot::ExtEntry) -> Result<PreparedRuntime, runtime::PrepareRuntimeError>,
{
    type Error = String;

    fn try_from(mut request: PrepareEntriesRequest<'_, F>) -> Result<Self, Self::Error> {
        let mut runtimes = Vec::new();
        let mut evidence = Vec::new();
        for entry in request.entries {
            if !entry
                .profile_enabled
                .get(request.profile)
                .copied()
                .unwrap_or(false)
            {
                continue;
            }
            match (request.prepare)(entry) {
                Ok(runtime) => {
                    if entry.source_hash.is_empty() {
                        evidence.push(Evidence {
                            id: entry.id.clone(),
                            profile: request.profile.into(),
                            source_hash: Some(runtime.source_hash.clone()),
                            ..Default::default()
                        });
                    }
                    runtimes.push(runtime);
                }
                Err(runtime::PrepareRuntimeError::Corrupt(error)) => {
                    evidence.push(Evidence {
                        id: entry.id.clone(),
                        profile: request.profile.into(),
                        error: Some(error),
                        ..Default::default()
                    });
                }
                Err(runtime::PrepareRuntimeError::Infrastructure(error)) => {
                    return Err(format!("failed to prepare extension {}: {error}", entry.id));
                }
            }
        }
        Ok(Self {
            runtimes,
            evidence: PreparedEvidence(evidence),
        })
    }
}

impl TryFrom<PreparedRuntimeLoader<'_>> for LoadedPreparedRuntimes {
    type Error = String;

    fn try_from(loader: PreparedRuntimeLoader<'_>) -> Result<Self, Self::Error> {
        let source_root = vmux_profile::Paths::from(()).data.join("extensions");
        let runtime_root = vmux_profile::Paths::from(())
            .data
            .clone()
            .join("extensions");
        let profile = String::from(vmux_profile::Profile::from(()));
        let PreparedEntries {
            runtimes: prepared,
            evidence,
        } = PreparedEntries::try_from(PrepareEntriesRequest {
            profile: profile.as_str(),
            entries: loader.0.entries.as_slice(),
            prepare: |entry: &snapshot::ExtEntry| {
                PreparedRuntime::try_from(PrepareRuntimeRequest {
                    source_root: &source_root,
                    runtime_store_root: &runtime_root,
                    profile: &profile,
                    entry,
                })
            },
        })?;
        let profile_dir =
            PathBuf::from(vmux_profile::StateDirectory(&vmux_profile::Paths::from(())));
        let cache = ServiceWorkerCache::from(profile_dir.as_path());
        <()>::try_from(ReconcileServiceWorkerCache {
            cache: &cache,
            prepared: &prepared,
        })?;
        let mut directories = Vec::new();
        let mut loaded = Vec::new();
        for runtime in &prepared {
            directories.push(runtime.dir.to_string_lossy().into_owned());
            loaded.push(runtime.extension_id.clone());
        }
        if directories.is_empty() {
            unsafe { env::remove_var("VMUX_LOAD_EXTENSIONS") };
        } else {
            unsafe { env::set_var("VMUX_LOAD_EXTENSIONS", directories.join(",")) };
        }
        <()>::try_from(WriteLoadedIds {
            store: FileStore(&source_root),
            profile: &profile,
            ids: &loaded,
        })?;
        Ok(Self {
            extensions: PreparedExtensions(prepared),
            evidence,
        })
    }
}

pub(crate) struct CatalogPermissionsMigration<'a>(pub(super) &'a Path);

impl TryFrom<(CatalogPermissionsMigration<'_>, &snapshot::Index)> for PreparedEvidence {
    type Error = String;

    fn try_from(
        (migration, index): (CatalogPermissionsMigration<'_>, &snapshot::Index),
    ) -> Result<Self, Self::Error> {
        let mut evidence = Vec::new();
        for entry in &index.entries {
            let expected = PathBuf::from(SourceDir(migration.0, &entry.id, &entry.version));
            let source = if expected.exists() {
                expected
            } else {
                PathBuf::try_from(LegacyPackageMigration {
                    root: migration.0,
                    id: &entry.id,
                    version: &entry.version,
                    expected_source_hash: &entry.source_hash,
                })?
            };
            let text = String::try_from(BoundedRegular(
                (source.join("manifest.json")).as_ref(),
                2 * 1024 * 1024,
            ))
            .map_err(|error| error.to_string())?;
            let parsed: ExtensionManifest = text.parse()?;
            evidence.push(Evidence {
                id: entry.id.clone(),
                declared_permissions: Some(parsed.permissions),
                optional_permissions: Some(parsed.optional_permissions),
                host_permissions: Some(parsed.host_permissions),
                optional_host_permissions: Some(parsed.optional_host_permissions),
                grant_enabled_profiles: true,
                ..Default::default()
            });
        }
        Ok(PreparedEvidence(evidence))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use super::*;
    use crate::{CatalogSnapshot, CorePlugin, ExtensionSchedule, Root, Seed};
    use bevy_app::prelude::App;
    use bevy_ecs::prelude::World;
    use vmux_ecs::time::TimePlugin;

    #[test]
    fn preparation_failure_disables_only_the_broken_extension() {
        let mut entries = Vec::new();
        for id in ["broken", "working"] {
            let mut profile_enabled = BTreeMap::new();
            profile_enabled.insert("personal".to_string(), true);
            entries.push(snapshot::ExtEntry {
                id: id.to_string(),
                name: id.to_string(),
                version: "1".to_string(),
                profile_enabled,
                source_hash: "source-hash".to_string(),
                ..Default::default()
            });
        }

        let PreparedEntries {
            runtimes: prepared,
            evidence,
        } = PreparedEntries::try_from(PrepareEntriesRequest {
            profile: "personal",
            entries: entries.as_slice(),
            prepare: |entry: &snapshot::ExtEntry| {
                if entry.id == "broken" {
                    Err(runtime::PrepareRuntimeError::Corrupt(
                        "source hash mismatch".to_string(),
                    ))
                } else {
                    Ok(PreparedRuntime::fixture(&entry.id, "runtime-hash"))
                }
            },
        })
        .unwrap();

        assert_eq!(evidence.0.len(), 1);
        assert!(
            entries[0]
                .profile_enabled
                .get("personal")
                .copied()
                .unwrap_or(false)
        );
        assert_eq!(evidence.0[0].id, "broken");
        assert!(evidence.0[0].error.is_some());
        assert!(
            entries[1]
                .profile_enabled
                .get("personal")
                .copied()
                .unwrap_or(false)
        );
        assert_eq!(
            prepared
                .iter()
                .map(|runtime| runtime.extension_id.as_str())
                .collect::<Vec<_>>(),
            ["working"]
        );
    }

    #[test]
    fn same_identity_updates_and_grant_changes_require_a_prepared_runtime_refresh() {
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut index = snapshot::Index::default();
        let mut profile_enabled = BTreeMap::new();
        profile_enabled.insert("personal".to_string(), true);
        index.entries.push(snapshot::ExtEntry {
            id: id.to_string(),
            name: id.to_string(),
            version: "1".to_string(),
            profile_enabled,
            source_hash: "source-hash".to_string(),
            ..Default::default()
        });
        let mut world = World::new();
        let entity = world
            .spawn(PreparedExtensions(vec![PreparedRuntime::fixture(
                id,
                "runtime-hash",
            )]))
            .id();
        let loaded = vec![id.to_string()];
        assert!(
            !ExtensionsUiState::from(PreparedRuntimeSnapshot {
                runtimes: world
                    .get::<PreparedExtensions>(entity)
                    .map(|prepared| prepared.0.as_slice()),
                index: &index,
                profile: "personal",
                loaded: &loaded,
            })
            .pending
        );
        index.entries[0].source_hash = "updated-source-hash".into();
        assert!(
            ExtensionsUiState::from(PreparedRuntimeSnapshot {
                runtimes: world
                    .get::<PreparedExtensions>(entity)
                    .map(|prepared| prepared.0.as_slice()),
                index: &index,
                profile: "personal",
                loaded: &loaded,
            })
            .pending
        );
        index.entries[0].source_hash = "source-hash".into();
        index.entries[0].approved_grants.insert(
            "personal".into(),
            snapshot::ExtensionGrants {
                permissions: vec!["storage".into()],
                host_permissions: Vec::new(),
            },
        );
        assert!(
            ExtensionsUiState::from(PreparedRuntimeSnapshot {
                runtimes: world
                    .get::<PreparedExtensions>(entity)
                    .map(|prepared| prepared.0.as_slice()),
                index: &index,
                profile: "personal",
                loaded: &loaded,
            })
            .pending
        );
        let mut updated = PreparedRuntime::fixture(id, "runtime-hash");
        updated.granted_permissions = vec!["storage".into()];
        world
            .entity_mut(entity)
            .insert(PreparedExtensions(vec![updated]));
        assert!(
            !ExtensionsUiState::from(PreparedRuntimeSnapshot {
                runtimes: world
                    .get::<PreparedExtensions>(entity)
                    .map(|prepared| prepared.0.as_slice()),
                index: &index,
                profile: "personal",
                loaded: &loaded,
            })
            .pending
        );
    }

    #[test]
    fn infrastructure_failure_keeps_extensions_enabled() {
        let mut entries = Vec::new();
        for id in ["broken", "working"] {
            let mut profile_enabled = BTreeMap::new();
            profile_enabled.insert("personal".to_string(), true);
            entries.push(snapshot::ExtEntry {
                id: id.to_string(),
                name: id.to_string(),
                version: "1".to_string(),
                profile_enabled,
                source_hash: "source-hash".to_string(),
                ..Default::default()
            });
        }

        let error = match PreparedEntries::try_from(PrepareEntriesRequest {
            profile: "personal",
            entries: entries.as_slice(),
            prepare: |entry: &snapshot::ExtEntry| {
                if entry.id == "broken" {
                    Err(runtime::PrepareRuntimeError::Infrastructure(
                        "read-only runtime store".to_string(),
                    ))
                } else {
                    Ok(PreparedRuntime::fixture(&entry.id, "runtime-hash"))
                }
            },
        }) {
            Ok(_) => panic!("expected infrastructure error"),
            Err(error) => error,
        };

        assert_eq!(
            error,
            "failed to prepare extension broken: read-only runtime store"
        );
        assert!(entries.iter().all(|entry| {
            entry
                .profile_enabled
                .get("personal")
                .copied()
                .unwrap_or(false)
        }));
    }

    #[test]
    fn migration_populates_every_entry_and_enabled_profile() {
        let root = vmux_test::TempDir::new("vmux-ext-load-migrate").unwrap();
        let ids = [
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        ];
        for (id, permission) in ids.iter().zip(["storage", "bookmarks"]) {
            let source = PathBuf::from(SourceDir(root.path(), id, "1"));
            fs::create_dir_all(&source).unwrap();
            fs::write(
                source.join("manifest.json"),
                serde_json::json!({
                    "manifest_version": 3,
                    "name": id,
                    "version": "1",
                    "permissions": [permission],
                })
                .to_string(),
            )
            .unwrap();
        }
        fs::write(
            root.path().join("index.json"),
            serde_json::json!({
                "version": 2,
                "entries": [
                    {
                        "id": ids[0], "name": "one", "version": "1", "popup": null,
                        "icon": null, "enabled": false,
                        "profile_enabled": {"personal": true}
                    },
                    {
                        "id": ids[1], "name": "two", "version": "1", "popup": null,
                        "icon": null, "enabled": false,
                        "profile_enabled": {"work": true}
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();
        let index = snapshot::Index::try_from(FileStore(root.path())).unwrap();
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, CorePlugin));
        let owner = app
            .world_mut()
            .spawn((Root(root.path().to_path_buf()), Seed(Ok(index))))
            .id();
        app.world_mut().run_schedule(ExtensionSchedule);
        let initial = app
            .world()
            .get::<CatalogSnapshot>(owner)
            .unwrap()
            .index
            .clone()
            .unwrap();
        let evidence =
            PreparedEvidence::try_from((CatalogPermissionsMigration(root.path()), &initial))
                .unwrap();
        app.world_mut().entity_mut(owner).insert(evidence);
        app.world_mut().run_schedule(ExtensionSchedule);
        let migrated = app
            .world()
            .get::<CatalogSnapshot>(owner)
            .unwrap()
            .index
            .clone()
            .unwrap();

        assert_eq!(migrated.entries[0].permissions, ["storage"]);
        assert_eq!(
            migrated.entries[0]
                .approved_grants
                .get("personal")
                .cloned()
                .unwrap_or_default()
                .permissions,
            ["storage"]
        );
        assert_eq!(migrated.entries[1].permissions, ["bookmarks"]);
        assert_eq!(
            migrated.entries[1]
                .approved_grants
                .get("work")
                .cloned()
                .unwrap_or_default()
                .permissions,
            ["bookmarks"]
        );
    }
}
