use std::path::PathBuf;

use crate::Paths;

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
        owner_crate: "vmux_tui",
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
        owner_crate: "vmux_agent",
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
        owner_crate: "vmux_agent",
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
        owner_crate: "vmux_agent",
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
        owner_crate: "vmux_mobile",
    },
];

#[derive(Clone, Copy, Debug)]
pub struct Storage<'a>(pub &'a Paths);

impl Storage<'_> {
    pub const WINDOW_STATE: &'static str = "window-state.json";
    pub const FLAG_OVERRIDES: &'static str = "flag_overrides.json";
}

#[derive(Clone, Copy, Debug)]
pub struct AgentApprovalsFile<'a>(pub &'a Paths);

impl From<AgentApprovalsFile<'_>> for PathBuf {
    fn from(AgentApprovalsFile(paths): AgentApprovalsFile<'_>) -> Self {
        Self::from(crate::StateDirectory(paths)).join("agent-approvals.ron")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ContainerSettingsFile<'a>(pub &'a Paths);

impl From<ContainerSettingsFile<'_>> for PathBuf {
    fn from(ContainerSettingsFile(paths): ContainerSettingsFile<'_>) -> Self {
        paths.data.join("containers").join("settings.ron")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{Isolated, Profile, StateDirectory};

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
        let paths = Paths::from((Isolated, Profile::from("work"), root.path().to_path_buf()));
        assert_eq!(
            PathBuf::from(AgentApprovalsFile(&paths)),
            PathBuf::from(StateDirectory(&paths)).join("agent-approvals.ron")
        );
        assert_eq!(
            PathBuf::from(ContainerSettingsFile(&paths)),
            paths.data.join("containers/settings.ron")
        );
    }
}
