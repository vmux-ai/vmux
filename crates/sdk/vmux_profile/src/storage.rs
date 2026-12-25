use std::path::PathBuf;

use crate::ProfilePaths;

pub(crate) mod fs;
pub(crate) mod lease;
#[cfg(feature = "logging")]
pub mod logging;
pub(crate) mod relocation;
pub mod service;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageScope {
    Config,
    ProfileState,
    SharedData,
    RuntimeData,
    RemoteApp,
    Secret,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageFormat {
    Ron,
    Sqlite,
    JsonCache,
    EncryptedBinary,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VaultSyncPolicy {
    Synced,
    Ignored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageEntry {
    pub id: &'static str,
    pub relative_path: &'static str,
    pub scope: StorageScope,
    pub format: StorageFormat,
    pub vault_sync: VaultSyncPolicy,
    pub owner_crate: &'static str,
}

pub const VAULT_IGNORED_ROOTS: &[&str] = &[
    "agents",
    "extensions",
    "lsp",
    "local",
    "profiles",
    "projects",
    "spaces",
    "workspace",
    "worktrees",
];

pub const VAULT_IGNORED_SUFFIXES: &[&str] = &[".local.ron", ".migrated", ".lock", ".tmp"];

pub const STORAGE_CATALOG: &[StorageEntry] = &[
    StorageEntry {
        id: "settings",
        relative_path: "settings.ron",
        scope: StorageScope::Config,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Synced,
        owner_crate: "vmux_setting",
    },
    StorageEntry {
        id: "tools_manifest",
        relative_path: "tools.ron",
        scope: StorageScope::Config,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Synced,
        owner_crate: "vmux_tool",
    },
    StorageEntry {
        id: "mcp_config",
        relative_path: "mcp.ron",
        scope: StorageScope::Config,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Synced,
        owner_crate: "vmux_mcp",
    },
    StorageEntry {
        id: "mcp_local_config",
        relative_path: "mcp.local.ron",
        scope: StorageScope::Config,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_mcp",
    },
    StorageEntry {
        id: "tui_config",
        relative_path: "cli/tui.ron",
        scope: StorageScope::Config,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Synced,
        owner_crate: "vmux_tui_app",
    },
    StorageEntry {
        id: "projects_manifest",
        relative_path: "projects/.projects.ron",
        scope: StorageScope::Config,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_project",
    },
    StorageEntry {
        id: "session",
        relative_path: "session.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_profile",
    },
    StorageEntry {
        id: "session_preferences",
        relative_path: "session-preferences.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_session",
    },
    StorageEntry {
        id: "agent_approvals",
        relative_path: "agent-approvals.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_acp",
    },
    StorageEntry {
        id: "bookmarks",
        relative_path: "bookmarks.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_bookmark",
    },
    StorageEntry {
        id: "folds",
        relative_path: "folds.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_editor",
    },
    StorageEntry {
        id: "media_permissions",
        relative_path: "media_permissions.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_desktop",
    },
    StorageEntry {
        id: "window_state",
        relative_path: "window-state.json",
        scope: StorageScope::ProfileState,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_desktop",
    },
    StorageEntry {
        id: "crash_reports",
        relative_path: "crash-reports/*.json",
        scope: StorageScope::ProfileState,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_desktop",
    },
    StorageEntry {
        id: "mcp_trust",
        relative_path: "mcp-trust.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_mcp",
    },
    StorageEntry {
        id: "flag_overrides",
        relative_path: "flag_overrides.json",
        scope: StorageScope::ProfileState,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_flag",
    },
    StorageEntry {
        id: "annotations",
        relative_path: "annotations/*.ron",
        scope: StorageScope::ProfileState,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_annotation",
    },
    StorageEntry {
        id: "handoffs",
        relative_path: "handoffs/*/*.json",
        scope: StorageScope::ProfileState,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_acp",
    },
    StorageEntry {
        id: "mcp_credentials",
        relative_path: "mcp-credentials/*.json",
        scope: StorageScope::Secret,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_profile",
    },
    StorageEntry {
        id: "workspace_store",
        relative_path: "store.ron",
        scope: StorageScope::SharedData,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_space",
    },
    StorageEntry {
        id: "accounts_db",
        relative_path: "accounts.sqlite",
        scope: StorageScope::SharedData,
        format: StorageFormat::Sqlite,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_account",
    },
    StorageEntry {
        id: "container_settings",
        relative_path: "containers/settings.ron",
        scope: StorageScope::SharedData,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_container",
    },
    StorageEntry {
        id: "container_inventory",
        relative_path: "containers/inventory.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_container",
    },
    StorageEntry {
        id: "container_engine_state",
        relative_path: "containers/engine-state.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_vm",
    },
    StorageEntry {
        id: "extensions_index",
        relative_path: "extensions/index.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_extension",
    },
    StorageEntry {
        id: "agents_registry",
        relative_path: "agents/registry.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_acp",
    },
    StorageEntry {
        id: "lsp_registry",
        relative_path: "lsp/registries/registry.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_editor",
    },
    StorageEntry {
        id: "flags_desktop",
        relative_path: "flags/desktop.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_app",
    },
    StorageEntry {
        id: "flags_daemon",
        relative_path: "flags/daemon.json",
        scope: StorageScope::SharedData,
        format: StorageFormat::JsonCache,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_app",
    },
    StorageEntry {
        id: "vault_manifest",
        relative_path: "vault/vault.ron",
        scope: StorageScope::SharedData,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_vault",
    },
    StorageEntry {
        id: "safe_storage",
        relative_path: "safe-storage/*/*.bin",
        scope: StorageScope::Secret,
        format: StorageFormat::EncryptedBinary,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_profile",
    },
    StorageEntry {
        id: "remote_authorizations",
        relative_path: "services/*.remote-authorizations.ron",
        scope: StorageScope::RuntimeData,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_service",
    },
    StorageEntry {
        id: "remote_pairing",
        relative_path: "pairing.ron",
        scope: StorageScope::RemoteApp,
        format: StorageFormat::Ron,
        vault_sync: VaultSyncPolicy::Ignored,
        owner_crate: "vmux_remote",
    },
];

#[derive(Clone, Copy, Debug)]
pub struct ProfileStorage<'a>(pub &'a ProfilePaths);

impl ProfilePaths {
    pub fn storage(&self) -> ProfileStorage<'_> {
        ProfileStorage(self)
    }
}

impl ProfileStorage<'_> {
    pub fn tools_manifest(self) -> PathBuf {
        self.0.config().join("tools.ron")
    }

    pub fn legacy_tools_manifest(self) -> PathBuf {
        self.0.config().join("tools").join("tools.toml")
    }

    pub fn legacy_registry_manifest(self) -> PathBuf {
        self.0.config().join("tools").join("registry.toml")
    }

    pub fn mcp_config(self) -> PathBuf {
        self.0.config().join("mcp.ron")
    }

    pub fn mcp_local_config(self) -> PathBuf {
        self.0.config().join("mcp.local.ron")
    }

    pub fn mcp_trust(self) -> PathBuf {
        self.0.profile().join("mcp-trust.ron")
    }

    pub fn tui_config(self) -> PathBuf {
        self.0.config().join("cli").join("tui.ron")
    }

    pub fn legacy_tui_config(self) -> PathBuf {
        self.0.config().join("cli").join("tui.json")
    }

    pub fn session_preferences(self) -> PathBuf {
        self.0.profile().join("session-preferences.ron")
    }

    pub fn legacy_onboarding(self) -> PathBuf {
        self.0.profile().join("onboarding.json")
    }

    pub fn legacy_agent_models(self) -> PathBuf {
        self.0.profile().join("agent-models.json")
    }

    pub fn legacy_agent_modes(self) -> PathBuf {
        self.0.profile().join("agent-modes.json")
    }

    pub fn agent_approvals(self) -> PathBuf {
        self.0.profile().join("agent-approvals.ron")
    }

    pub fn legacy_agent_approvals(self) -> PathBuf {
        self.0.profile().join("agent-approvals.json")
    }

    pub fn container_settings(self) -> PathBuf {
        self.0.shared_data().join("containers").join("settings.ron")
    }

    pub fn legacy_container_settings(self) -> PathBuf {
        self.0
            .shared_data()
            .join("containers")
            .join("settings.json")
    }

    pub fn container_inventory(self) -> PathBuf {
        self.0
            .shared_data()
            .join("containers")
            .join("inventory.json")
    }

    pub fn container_engine_state(self) -> PathBuf {
        self.0
            .shared_data()
            .join("containers")
            .join("engine-state.json")
    }

    pub fn accounts_db(self) -> PathBuf {
        self.0.shared_data().join("accounts.sqlite")
    }

    pub fn bookmarks(self) -> PathBuf {
        self.0.profile().join("bookmarks.ron")
    }

    pub fn folds(self) -> PathBuf {
        self.0.profile().join("folds.ron")
    }

    pub fn media_permissions(self) -> PathBuf {
        self.0.profile().join("media_permissions.ron")
    }

    pub fn window_state(self) -> PathBuf {
        self.0.profile().join("window-state.json")
    }

    pub fn projects_manifest(self) -> PathBuf {
        self.0.projects().join(".projects.ron")
    }

    pub fn extensions_index(self) -> PathBuf {
        self.0.extensions().join("index.json")
    }

    pub fn agents_registry(self) -> PathBuf {
        self.0.agents().join("registry.json")
    }

    pub fn lsp_registry(self) -> PathBuf {
        self.0.lsp().join("registries").join("registry.json")
    }

    pub fn flags_cache(self, role: &str) -> PathBuf {
        self.0
            .application_data()
            .join("flags")
            .join(format!("{role}.json"))
    }

    pub fn flag_overrides(self) -> PathBuf {
        self.0.profile().join("flag_overrides.json")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::Profile;

    #[test]
    fn storage_catalog_has_unique_ids_and_non_empty_fields() {
        let mut ids = BTreeSet::new();
        for entry in STORAGE_CATALOG {
            assert!(!entry.id.is_empty());
            assert!(!entry.relative_path.is_empty());
            assert!(!entry.owner_crate.is_empty());
            assert!(ids.insert(entry.id), "duplicate catalog id {}", entry.id);
            if entry.vault_sync == VaultSyncPolicy::Synced {
                assert_eq!(entry.scope, StorageScope::Config);
                assert_eq!(entry.format, StorageFormat::Ron);
            }
        }
    }

    #[test]
    fn profile_storage_resolves_canonical_and_legacy_paths() {
        let root = tempfile::tempdir().unwrap();
        let paths = ProfilePaths::isolated_at(Profile::named("work"), root.path().to_path_buf());
        let storage = paths.storage();
        assert_eq!(storage.tools_manifest(), paths.config().join("tools.ron"));
        assert_eq!(
            storage.legacy_tools_manifest(),
            paths.config().join("tools/tools.toml")
        );
        assert_eq!(storage.mcp_config(), paths.config().join("mcp.ron"));
        assert_eq!(storage.tui_config(), paths.config().join("cli/tui.ron"));
        assert_eq!(
            storage.session_preferences(),
            paths.profile().join("session-preferences.ron")
        );
        assert_eq!(
            storage.agent_approvals(),
            paths.profile().join("agent-approvals.ron")
        );
        assert_eq!(
            storage.container_settings(),
            paths.shared_data().join("containers/settings.ron")
        );
        assert_eq!(
            storage.flag_overrides(),
            paths.profile().join("flag_overrides.json")
        );
    }
}
