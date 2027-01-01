use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use vmux_manifest::manifest::{FeatureManifest, ParsedManifestSection};

#[derive(Deserialize)]
struct BrowserFeaturePolicy {
    extension: CapabilityMatrix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CapabilityKind {
    Method,
    Event,
    Property,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapabilityStatus {
    Native,
    Bridged,
    Unsupported { reason: String },
    Untested,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityEntry {
    pub platform: String,
    pub namespace: String,
    pub member: String,
    pub kind: CapabilityKind,
    pub status: CapabilityStatus,
    pub owner: Option<String>,
    pub scenario: Option<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityMatrix {
    pub chromium_major: u32,
    pub entries: Vec<CapabilityEntry>,
}

impl TryFrom<&FeatureManifest> for CapabilityMatrix {
    type Error = Option<String>;

    fn try_from(manifest: &FeatureManifest) -> Result<Self, Self::Error> {
        let Some(policy) =
            ParsedManifestSection::<BrowserFeaturePolicy>::try_from(&manifest.policy)
                .map_err(|error| Some(error.to_string()))?
                .0
        else {
            return Err(None);
        };
        let matrix = policy.extension;
        let mut keys = HashSet::new();
        for entry in &matrix.entries {
            let key = (
                entry.platform.as_str(),
                entry.namespace.as_str(),
                entry.member.as_str(),
                entry.kind,
            );
            if !keys.insert(key) {
                return Err(Some(format!(
                    "duplicate capability {}.{} on {}",
                    entry.namespace, entry.member, entry.platform
                )));
            }
            if matches!(
                entry.status,
                CapabilityStatus::Native | CapabilityStatus::Bridged
            ) && entry.scenario.as_deref().is_none_or(str::is_empty)
            {
                return Err(Some(format!(
                    "{}.{} on {} is {:?} without a scenario",
                    entry.namespace, entry.member, entry.platform, entry.status
                )));
            }
        }
        Ok(matrix)
    }
}

#[cfg(test)]
impl CapabilityMatrix {
    pub fn embedded() -> Result<Self, String> {
        let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
        Self::try_from(manifest).map_err(|error| {
            error.unwrap_or_else(|| "browser feature manifest has no extension policy".to_string())
        })
    }
}

impl From<(&CapabilityMatrix, &crate::protocol::ApiRequest)>
    for crate::protocol::ExtensionApiError
{
    fn from((matrix, request): (&CapabilityMatrix, &crate::protocol::ApiRequest)) -> Self {
        let platform = super::broker::ExtensionEnvironment::PLATFORM;
        let member = format!("{}.{}", request.namespace, request.method);
        let Some(capability) = matrix.entries.iter().find(|entry| {
            entry.platform == platform
                && entry.namespace == request.namespace
                && entry.member == request.method
                && entry.kind == CapabilityKind::Method
        }) else {
            return Self::from((
                "unsupported_api",
                format!(
                    "{member} is not listed for Chromium {} on {platform}",
                    matrix.chromium_major
                ),
            ));
        };
        let (code, status) = match &capability.status {
            CapabilityStatus::Untested => ("unsupported_api", "Untested".to_string()),
            CapabilityStatus::Unsupported { reason } => {
                ("unsupported_api", format!("Unsupported: {reason}"))
            }
            CapabilityStatus::Native => ("native_api_not_bridged", "Native".to_string()),
            CapabilityStatus::Bridged => ("bridge_handler_missing", "Bridged".to_string()),
        };
        Self::from((
            code,
            format!(
                "{member} is {status} for Chromium {} on {platform}",
                matrix.chromium_major
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_matrix_has_unique_entries_for_chromium_148() {
        let matrix = CapabilityMatrix::embedded().unwrap();
        assert_eq!(matrix.chromium_major, 148);
        let entry = matrix
            .entries
            .iter()
            .find(|entry| {
                entry.platform == "macos"
                    && entry.namespace == "runtime"
                    && entry.member == "sendMessage"
                    && entry.kind == CapabilityKind::Method
            })
            .unwrap();
        assert_eq!(entry.status, CapabilityStatus::Untested);
    }

    #[test]
    fn advertised_entries_require_scenarios() {
        let manifest = FeatureManifest::try_from(
            r#"(
                name: "test",
                policy: Some((
                    extension: (
                        chromium_major: 148,
                        entries: [
                            (
                                platform: "macos",
                                namespace: "runtime",
                                member: "sendMessage",
                                kind: Method,
                                status: Native,
                                owner: Some("cef"),
                                scenario: None,
                            ),
                        ],
                    ),
                )),
            )"#,
        )
        .unwrap();
        assert_eq!(
            CapabilityMatrix::try_from(&manifest).unwrap_err(),
            Some("runtime.sendMessage on macos is Native without a scenario".to_string())
        );
    }
}
