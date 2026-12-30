use std::collections::BTreeSet;

use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::manifest::ValidFeatureManifest;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
    #[serde(default)]
    pub provides: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub sdk: Option<String>,
    #[serde(default)]
    pub bevy: Option<String>,
    #[serde(default)]
    pub lifecycle: Lifecycle,
}

impl TryFrom<&Metadata> for ValidFeatureManifest {
    type Error = String;

    fn try_from(metadata: &Metadata) -> Result<Self, Self::Error> {
        let check_id = |value: &str| {
            if value.is_empty()
                || value.len() > 256
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-:".contains(&byte))
            {
                return Err(format!("invalid composition identifier {value:?}"));
            }
            Ok(())
        };
        check_id(&metadata.id)?;
        Version::parse(&metadata.version)
            .map_err(|error| format!("feature {} has an invalid version: {error}", metadata.id))?;
        if let Some(version) = &metadata.sdk {
            VersionReq::parse(version).map_err(|error| {
                format!(
                    "feature {} has an invalid SDK requirement: {error}",
                    metadata.id
                )
            })?;
        }
        for values in [
            &metadata.provides,
            &metadata.capabilities,
            &metadata.permissions,
            &metadata.targets,
            &metadata.lifecycle.startup,
            &metadata.lifecycle.shutdown,
        ] {
            if values.len() > 256 {
                return Err(format!("feature {} exceeds metadata limits", metadata.id));
            }
            let mut seen = BTreeSet::new();
            for value in values {
                check_id(value)?;
                if !seen.insert(value) {
                    return Err(format!(
                        "feature {} repeats metadata value {value}",
                        metadata.id
                    ));
                }
            }
        }
        if metadata.dependencies.len() > 256 {
            return Err(format!("feature {} exceeds dependency limits", metadata.id));
        }
        let mut seen = BTreeSet::new();
        for dependency in &metadata.dependencies {
            check_id(&dependency.id)?;
            VersionReq::parse(&dependency.version)
                .map_err(|error| format!("invalid dependency {}: {error}", dependency.id))?;
            if dependency.id == metadata.id || !seen.insert(&dependency.id) {
                return Err(format!(
                    "feature {} has an invalid dependency {}",
                    metadata.id, dependency.id
                ));
            }
        }
        Ok(Self)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub version: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lifecycle {
    #[serde(default)]
    pub startup: Vec<String>,
    #[serde(default)]
    pub shutdown: Vec<String>,
}
