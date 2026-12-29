use std::collections::{BTreeMap, HashSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub popup: Option<String>,
    pub icon: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub profile_enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub profile_pinned: BTreeMap<String, bool>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub optional_permissions: Vec<String>,
    #[serde(default)]
    pub host_permissions: Vec<String>,
    #[serde(default)]
    pub optional_host_permissions: Vec<String>,
    #[serde(default)]
    pub approved_grants: BTreeMap<String, ExtensionGrants>,
    #[serde(default)]
    pub source_hash: String,
    #[serde(default)]
    pub public_key_b64: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionGrants {
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub host_permissions: Vec<String>,
}

pub struct GrantsCovered(pub bool);

impl From<(&ExtensionGrants, &[String], &[String])> for GrantsCovered {
    fn from(
        (grants, permissions, host_permissions): (&ExtensionGrants, &[String], &[String]),
    ) -> Self {
        Self(
            permissions
                .iter()
                .all(|permission| grants.permissions.contains(permission))
                && host_permissions
                    .iter()
                    .all(|permission| grants.host_permissions.contains(permission)),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub(crate) version: u32,
    pub entries: Vec<ExtEntry>,
    #[serde(skip)]
    pub(crate) migrated: bool,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            version: Index::VERSION,
            entries: Vec::new(),
            migrated: false,
        }
    }
}

impl Index {
    const VERSION: u32 = 3;
}

impl TryFrom<&Index> for () {
    type Error = String;

    fn try_from(index: &Index) -> Result<Self, Self::Error> {
        if index.version > Index::VERSION {
            return Err("unsupported extension index version".into());
        }
        let mut ids = HashSet::new();
        for entry in &index.entries {
            if entry.id.len() != 32 || !entry.id.bytes().all(|byte| (b'a'..=b'p').contains(&byte)) {
                return Err("invalid extension package identity".into());
            }
            if !ids.insert(&entry.id) {
                return Err("duplicate extension package identity".into());
            }
            if entry.version.is_empty()
                || entry.version == "."
                || entry.version == ".."
                || entry.version.contains(['/', '\\'])
            {
                return Err("invalid extension package version".into());
            }
            #[cfg(feature = "host")]
            for pattern in entry
                .host_permissions
                .iter()
                .chain(entry.optional_host_permissions.iter())
                .chain(
                    entry
                        .approved_grants
                        .values()
                        .flat_map(|grants| grants.host_permissions.iter()),
                )
            {
                crate::match_pattern::ExtensionMatchPattern::parse(pattern)
                    .map_err(|error| format!("invalid extension host permission: {error}"))?;
            }
        }
        Ok(())
    }
}

impl FromStr for Index {
    type Err = String;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        let mut index: Self = serde_json::from_str(source).map_err(|error| error.to_string())?;
        if index.version > Index::VERSION {
            return Err("unsupported extension index version".into());
        }
        if index.version < Index::VERSION {
            for entry in &mut index.entries {
                if index.version == 0 {
                    entry.profile_enabled.clear();
                    entry
                        .profile_enabled
                        .insert("personal".into(), entry.enabled);
                }
                entry.enabled = false;
                for (profile, enabled) in &entry.profile_enabled {
                    if *enabled {
                        entry
                            .approved_grants
                            .entry(profile.clone())
                            .or_insert_with(|| ExtensionGrants {
                                permissions: entry.permissions.clone(),
                                host_permissions: entry.host_permissions.clone(),
                            });
                    }
                }
            }
            index.version = Index::VERSION;
            index.migrated = true;
        }
        <()>::try_from(&index)?;
        Ok(index)
    }
}

impl ExtEntry {
    pub fn enabled_for(&self, profile: &str) -> bool {
        self.profile_enabled.get(profile).copied().unwrap_or(false)
    }

    pub fn pinned_for(&self, profile: &str) -> bool {
        self.profile_pinned.get(profile).copied().unwrap_or(false)
    }

    pub fn grants_for(&self, profile: &str) -> ExtensionGrants {
        self.approved_grants
            .get(profile)
            .cloned()
            .unwrap_or_default()
    }
}
