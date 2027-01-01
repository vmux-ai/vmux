use std::path::{Component, Path};
use std::str::FromStr;

use serde_json::Value;
use vmux_path::BoundedRegular;

use crate::match_pattern::ExtensionMatchPattern;
use crate::storage::RegularAtomicWrite;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionManifest {
    pub manifest_version: u32,
    pub name: String,
    pub version: String,
    pub popup: Option<String>,
    pub icon: Option<String>,
    pub default_locale: Option<String>,
    pub permissions: Vec<String>,
    pub optional_permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    pub optional_host_permissions: Vec<String>,
}

impl ExtensionManifest {
    const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
    const MAX_MESSAGES_BYTES: u64 = 4 * 1024 * 1024;
}

impl FromStr for ExtensionManifest {
    type Err = String;

    fn from_str(json: &str) -> Result<Self, Self::Err> {
        let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
        Self::try_from(ManifestJson(value))
    }
}

pub struct PrepareUnpackedManifest<'a> {
    pub dir: &'a Path,
    pub key_b64: &'a str,
}

impl TryFrom<PrepareUnpackedManifest<'_>> for () {
    type Error = String;

    fn try_from(request: PrepareUnpackedManifest<'_>) -> Result<Self, Self::Error> {
        let path = request.dir.join("manifest.json");
        let bytes = Vec::<u8>::try_from(BoundedRegular(
            path.as_ref(),
            ExtensionManifest::MAX_MANIFEST_BYTES,
        ))
        .map_err(|error| error.to_string())?;
        let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
        let mut manifest: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let Some(object) = manifest.as_object_mut() else {
            return Err("manifest is not an object".into());
        };
        let mut changed = false;
        if object.get("key").and_then(Value::as_str) != Some(request.key_b64) {
            object.insert(
                "key".to_string(),
                Value::String(request.key_b64.to_string()),
            );
            changed = true;
        }
        if changed {
            let output =
                serde_json::to_string_pretty(&manifest).map_err(|error| error.to_string())?;
            <()>::try_from(RegularAtomicWrite {
                path: &path,
                contents: output.as_bytes(),
            })?;
        }
        Ok(())
    }
}

pub struct ResolvedManifestName(pub String);

impl From<(&ExtensionManifest, &Path)> for ResolvedManifestName {
    fn from((manifest, dir): (&ExtensionManifest, &Path)) -> Self {
        let raw = manifest.name.trim();
        if let Some(message_key) = raw
            .strip_prefix("__MSG_")
            .and_then(|value| value.strip_suffix("__"))
            && let Some(locale) = manifest.default_locale.as_deref()
        {
            let path = dir.join("_locales").join(locale).join("messages.json");
            if let Ok(bytes) = Vec::<u8>::try_from(BoundedRegular(
                path.as_ref(),
                ExtensionManifest::MAX_MESSAGES_BYTES,
            )) && let Ok(text) = String::from_utf8(bytes)
                && let Ok(value) = serde_json::from_str::<Value>(&text)
                && let Some(object) = value.as_object()
                && let Some(entry) = object.get(message_key).or_else(|| {
                    object
                        .iter()
                        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(message_key))
                        .map(|(_, value)| value)
                })
                && let Some(message) = entry.get("message").and_then(Value::as_str)
            {
                return Self(message.to_string());
            }
        }
        Self(raw.to_string())
    }
}

struct ManifestJson(Value);

impl TryFrom<ManifestJson> for ExtensionManifest {
    type Error = String;

    fn try_from(source: ManifestJson) -> Result<Self, Self::Error> {
        let value = &source.0;
        let manifest_version = value
            .get("manifest_version")
            .and_then(Value::as_u64)
            .and_then(|version| u32::try_from(version).ok())
            .filter(|version| matches!(version, 2 | 3))
            .ok_or("manifest_version must be 2 or 3")?;
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let version = value
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let components = version.split('.').collect::<Vec<_>>();
        if components.is_empty() || components.len() > 4 {
            return Err("manifest version must contain one to four components".into());
        }
        for component in components {
            if component.is_empty()
                || !component.bytes().all(|byte| byte.is_ascii_digit())
                || (component.len() > 1 && component.starts_with('0'))
                || component.parse::<u16>().is_err()
            {
                return Err("manifest version component is invalid".into());
            }
        }
        let action = ParsedManifestAction::try_from(ManifestAction(
            value
                .get("action")
                .or_else(|| value.get("browser_action"))
                .cloned(),
        ))?;
        let default_locale = value
            .get("default_locale")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(locale) = default_locale.as_deref()
            && (locale.is_empty()
                || !locale
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')))
        {
            return Err("manifest default_locale is invalid".into());
        }
        let parsed = ManifestPermissions::try_from((value, manifest_version))?;
        Ok(ExtensionManifest {
            manifest_version,
            name,
            version,
            popup: action.popup,
            icon: action.icon,
            default_locale,
            permissions: parsed.permissions,
            optional_permissions: parsed.optional_permissions,
            host_permissions: parsed.host_permissions,
            optional_host_permissions: parsed.optional_host_permissions,
        })
    }
}

struct ManifestAction(Option<Value>);

struct ParsedManifestAction {
    popup: Option<String>,
    icon: Option<String>,
}

impl TryFrom<ManifestAction> for ParsedManifestAction {
    type Error = String;

    fn try_from(action: ManifestAction) -> Result<Self, Self::Error> {
        let popup = action
            .0
            .as_ref()
            .and_then(|value| value.get("default_popup"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let icon = action
            .0
            .as_ref()
            .and_then(|value| value.get("default_icon"))
            .and_then(|value| {
                if let Some(path) = value.as_str() {
                    return Some(path.to_string());
                }
                let map = value.as_object()?;
                let mut best: Option<(u32, String)> = None;
                for (size_key, icon_value) in map {
                    let (Ok(size), Some(path)) = (size_key.parse::<u32>(), icon_value.as_str())
                    else {
                        continue;
                    };
                    let prefer = size <= 48;
                    let better = match &best {
                        None => true,
                        Some((best_size, _)) => {
                            let best_prefer = *best_size <= 48;
                            match (prefer, best_prefer) {
                                (true, false) => true,
                                (false, true) => false,
                                (true, true) | (false, false) => size > *best_size,
                            }
                        }
                    };
                    if better {
                        best = Some((size, path.to_string()));
                    }
                }
                best.map(|(_, path)| path)
            });
        for (kind, path) in [("popup", popup.as_deref()), ("icon", icon.as_deref())] {
            if let Some(path) = path
                && (path.is_empty()
                    || path.contains('\\')
                    || Path::new(path).components().any(|component| {
                        !matches!(component, Component::Normal(_) | Component::CurDir)
                    }))
            {
                return Err(format!("manifest {kind} path is invalid"));
            }
        }
        Ok(Self { popup, icon })
    }
}

struct ManifestPermissions {
    permissions: Vec<String>,
    optional_permissions: Vec<String>,
    host_permissions: Vec<String>,
    optional_host_permissions: Vec<String>,
}

impl ManifestPermissions {
    const MAX_PERMISSION_COUNT: usize = 256;
    const MAX_PERMISSION_LENGTH: usize = 1024;
    const MAX_PERMISSION_BYTES: usize = 64 * 1024;
}

struct ManifestStringArray(Vec<String>);

impl TryFrom<(&Value, &str)> for ManifestStringArray {
    type Error = String;

    fn try_from((value, key): (&Value, &str)) -> Result<Self, Self::Error> {
        let Some(value) = value.get(key) else {
            return Ok(Self(Vec::new()));
        };
        let values = value
            .as_array()
            .ok_or_else(|| format!("manifest {key} must be an array"))?;
        if values.len() > ManifestPermissions::MAX_PERMISSION_COUNT {
            return Err(format!("manifest {key} exceeds permission count limit"));
        }
        let mut total = 0;
        let mut entries = Vec::with_capacity(values.len());
        for entry in values {
            let text = entry
                .as_str()
                .ok_or_else(|| format!("manifest {key} entries must be strings"))?;
            if text.len() > ManifestPermissions::MAX_PERMISSION_LENGTH {
                return Err(format!("manifest {key} entry exceeds length limit"));
            }
            total += text.len();
            if total > ManifestPermissions::MAX_PERMISSION_BYTES {
                return Err(format!("manifest {key} exceeds byte limit"));
            }
            entries.push(text.to_string());
        }
        Ok(Self(entries))
    }
}

impl TryFrom<(&Value, u32)> for ManifestPermissions {
    type Error = String;

    fn try_from((value, manifest_version): (&Value, u32)) -> Result<Self, Self::Error> {
        let mut permissions = ManifestStringArray::try_from((value, "permissions"))?.0;
        let mut optional_permissions =
            ManifestStringArray::try_from((value, "optional_permissions"))?.0;
        let mut host_permissions = ManifestStringArray::try_from((value, "host_permissions"))?.0;
        let mut optional_host_permissions =
            ManifestStringArray::try_from((value, "optional_host_permissions"))?.0;
        if manifest_version == 2 {
            if !host_permissions.is_empty() || !optional_host_permissions.is_empty() {
                return Err("manifest version 2 cannot declare host_permissions fields".into());
            }
            host_permissions.extend(
                permissions
                    .extract_if(.., |permission| {
                        permission == "<all_urls>" || permission.contains("://")
                    })
                    .collect::<Vec<_>>(),
            );
            optional_host_permissions.extend(
                optional_permissions
                    .extract_if(.., |permission| {
                        permission == "<all_urls>" || permission.contains("://")
                    })
                    .collect::<Vec<_>>(),
            );
        } else if permissions
            .iter()
            .any(|permission| permission == "<all_urls>" || permission.contains("://"))
            || optional_permissions
                .iter()
                .any(|permission| permission == "<all_urls>" || permission.contains("://"))
        {
            return Err("manifest version 3 host patterns must use host_permissions fields".into());
        }
        for pattern in host_permissions
            .iter()
            .chain(optional_host_permissions.iter())
        {
            ExtensionMatchPattern::try_from(pattern.as_str())?;
        }
        host_permissions.sort();
        host_permissions.dedup();
        optional_host_permissions.sort();
        optional_host_permissions.dedup();
        Ok(Self {
            permissions,
            optional_permissions,
            host_permissions,
            optional_host_permissions,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn parses_mv3_action() {
        let m: ExtensionManifest = r#"{
            "manifest_version": 3,
            "name": "uBlock", "version": "1.6",
            "action": { "default_popup": "popup.html", "default_icon": { "16": "i16.png", "32": "i32.png" } }
        }"#
        .parse()
        .unwrap();
        assert_eq!(m.name, "uBlock");
        assert_eq!(m.version, "1.6");
        assert_eq!(m.popup.as_deref(), Some("popup.html"));
        assert_eq!(m.icon.as_deref(), Some("i32.png"));
    }

    #[test]
    fn rejects_unsafe_version_and_resource_paths() {
        for manifest in [
            r#"{"manifest_version":3,"name":"x","version":"../1"}"#,
            r#"{"manifest_version":3,"name":"x","version":"01"}"#,
            r#"{"manifest_version":3,"name":"x","version":"1.2.3.4.5"}"#,
            r#"{"manifest_version":3,"name":"x","version":"1","action":{"default_icon":"../secret"}}"#,
            r#"{"manifest_version":3,"name":"x","version":"1","action":{"default_popup":"/tmp/page.html"}}"#,
        ] {
            assert!(
                manifest.parse::<ExtensionManifest>().is_err(),
                "accepted {manifest}"
            );
        }
    }

    #[test]
    fn parses_api_and_host_permissions() {
        let m: ExtensionManifest = r#"{
                "name": "x",
                "version": "1",
                "manifest_version": 3,
                "permissions": ["storage"],
                "optional_permissions": ["history"],
                "host_permissions": ["https://example.com/*"],
                "optional_host_permissions": ["https://optional.example/*"]
            }"#
        .parse()
        .unwrap();

        assert_eq!(m.permissions, ["storage"]);
        assert_eq!(m.optional_permissions, ["history"]);
        assert_eq!(m.host_permissions, ["https://example.com/*"]);
        assert_eq!(m.optional_host_permissions, ["https://optional.example/*"]);
    }

    #[test]
    fn parses_mv2_host_permissions_from_permissions() {
        let m: ExtensionManifest = r#"{
                "manifest_version": 2,
                "name": "x",
                "version": "1",
                "permissions": ["storage", "https://legacy.example/*"],
                "optional_permissions": ["history", "https://legacy-optional.example/*"]
            }"#
        .parse()
        .unwrap();

        assert_eq!(m.permissions, ["storage"]);
        assert_eq!(m.optional_permissions, ["history"]);
        assert_eq!(m.host_permissions, ["https://legacy.example/*"]);
        assert_eq!(
            m.optional_host_permissions,
            ["https://legacy-optional.example/*"]
        );
    }

    #[test]
    fn parses_mv2_browser_action_and_string_icon() {
        let m: ExtensionManifest = r#"{
            "manifest_version": 2,
            "name": "x", "version": "2",
            "browser_action": { "default_popup": "p.html", "default_icon": "icon.png" }
        }"#
        .parse()
        .unwrap();
        assert_eq!(m.popup.as_deref(), Some("p.html"));
        assert_eq!(m.icon.as_deref(), Some("icon.png"));
    }

    #[test]
    fn no_action_means_no_icon() {
        let m: ExtensionManifest =
            r#"{ "manifest_version": 3, "name": "bg", "version": "1", "icons": { "48": "x.png" } }"#
                .parse()
                .unwrap();
        assert!(m.popup.is_none());
        assert!(m.icon.is_none());
    }

    #[test]
    fn picks_largest_within_48() {
        let m: ExtensionManifest = r#"{ "manifest_version": 3, "name": "x", "version": "1", "action": { "default_icon": { "16": "a.png", "48": "b.png", "128": "c.png" } } }"#
            .parse()
            .unwrap();
        assert_eq!(m.icon.as_deref(), Some("b.png"));
    }

    #[test]
    fn falls_back_to_largest_above_48() {
        let m: ExtensionManifest = r#"{ "manifest_version": 3, "name": "x", "version": "1", "action": { "default_icon": { "64": "a.png", "128": "b.png" } } }"#
            .parse()
            .unwrap();
        assert_eq!(m.icon.as_deref(), Some("b.png"));
    }

    #[test]
    fn prepare_unpacked_overwrites_mismatched_or_non_string_key() {
        let dir = vmux_test::TempDir::new("vmux-ext-manifest").unwrap();
        let manifest_path = dir
            .write_file(
                "manifest.json",
                r#"{"manifest_version":3,"name":"x","version":"1","key":"attacker-key"}"#,
            )
            .unwrap();
        <()>::try_from(PrepareUnpackedManifest {
            dir: dir.path(),
            key_b64: "verified-key",
        })
        .unwrap();
        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(
            parsed.get("key").and_then(Value::as_str),
            Some("verified-key")
        );

        fs::write(
            &manifest_path,
            r#"{"manifest_version":3,"name":"x","version":"1","key":123}"#,
        )
        .unwrap();
        <()>::try_from(PrepareUnpackedManifest {
            dir: dir.path(),
            key_b64: "verified-key",
        })
        .unwrap();
        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(
            parsed.get("key").and_then(Value::as_str),
            Some("verified-key")
        );
    }
}
