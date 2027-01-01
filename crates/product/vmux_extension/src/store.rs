use std::path::{Path, PathBuf};

pub use crate::snapshot::{ExtEntry, ExtensionGrants, Index};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionStore {
    pub root: PathBuf,
}

impl Default for ExtensionStore {
    fn default() -> Self {
        Self {
            root: vmux_profile::Paths::from(()).data.join("extensions"),
        }
    }
}

impl From<PathBuf> for ExtensionStore {
    fn from(root: PathBuf) -> Self {
        Self { root }
    }
}

impl From<&Path> for ExtensionStore {
    fn from(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

impl From<&crate::Root> for ExtensionStore {
    fn from(root: &crate::Root) -> Self {
        Self {
            root: root.0.clone(),
        }
    }
}

impl AsRef<Path> for ExtensionStore {
    fn as_ref(&self) -> &Path {
        &self.root
    }
}

impl TryFrom<&ExtensionStore> for Index {
    type Error = String;

    fn try_from(store: &ExtensionStore) -> Result<Self, Self::Error> {
        Index::try_from(crate::filesystem::FileStore(&store.root))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use crate::filesystem::{FileStore, WriteIndex};

    impl ExtEntry {
        fn fixture(id: &str, enabled: bool) -> Self {
            let mut profile_enabled = BTreeMap::new();
            profile_enabled.insert("personal".into(), enabled);
            ExtEntry {
                id: id.into(),
                name: id.into(),
                version: "1".into(),
                popup: None,
                icon: None,
                enabled: false,
                profile_enabled,
                profile_pinned: BTreeMap::new(),
                permissions: Vec::new(),
                optional_permissions: Vec::new(),
                host_permissions: Vec::new(),
                optional_host_permissions: Vec::new(),
                approved_grants: BTreeMap::new(),
                source_hash: String::new(),
                public_key_b64: None,
            }
        }
    }

    #[test]
    fn index_round_trip() {
        let dir = vmux_test::TempDir::new("vmux-ext-store").unwrap();
        let store = ExtensionStore::from(dir.path());
        let mut idx = Index::default();
        idx.entries
            .push(ExtEntry::fixture("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", true));
        <()>::try_from(WriteIndex(FileStore(store.as_ref()), &idx)).unwrap();
        let loaded = Index::try_from(&store).unwrap();
        assert_eq!(loaded.entries.len(), 1);
        assert!(
            loaded.entries[0]
                .profile_enabled
                .get("personal")
                .copied()
                .unwrap_or(false)
        );
    }

    #[test]
    fn legacy_global_enablement_migrates_only_to_personal_profile() {
        let root = vmux_test::TempDir::new("vmux-ext-legacy").unwrap();
        let store = ExtensionStore::from(root.path());
        root.write_file(
            "index.json",
            serde_json::json!({
                "entries": [{
                    "id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "name": "legacy",
                    "version": "1",
                    "popup": null,
                    "icon": null,
                    "enabled": true
                }]
            })
            .to_string(),
        )
        .unwrap();

        let index = Index::try_from(&store).unwrap();
        let entry = &index.entries[0];

        assert!(index.migrated);
        assert!(
            entry
                .profile_enabled
                .get("personal")
                .copied()
                .unwrap_or(false)
        );
        assert!(!entry.profile_enabled.get("work").copied().unwrap_or(false));
        assert!(!entry.enabled);
    }
}
