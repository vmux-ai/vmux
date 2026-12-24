use std::path::Path;

use serde_json::Value;
use vmux_path::BoundedFile;

use crate::filesystem::RegularAtomicWrite;
use crate::match_pattern::ExtensionMatchPattern;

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

    pub fn prepare_unpacked(dir: &Path, key_b64: &str, _popup: Option<&str>) -> Result<(), String> {
        let path = dir.join("manifest.json");
        let bytes = BoundedFile::read_regular(&path, Self::MAX_MANIFEST_BYTES)
            .map_err(|error| error.to_string())?;
        let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
        let mut manifest: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        let Some(object) = manifest.as_object_mut() else {
            return Err("manifest is not an object".into());
        };
        let mut changed = false;
        if object.get("key").and_then(Value::as_str) != Some(key_b64) {
            object.insert("key".to_string(), Value::String(key_b64.to_string()));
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

    pub fn resolve_name(&self, dir: &Path) -> String {
        let raw = self.name.trim();
        if let Some(message_key) = raw
            .strip_prefix("__MSG_")
            .and_then(|value| value.strip_suffix("__"))
            && let Some(locale) = self.default_locale.as_deref()
            && let Some(resolved) = Self::read_message(dir, locale, message_key)
        {
            return resolved;
        }
        raw.to_string()
    }

    pub fn parse(json: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
        ManifestJson(value).parse()
    }

    fn read_message(dir: &Path, locale: &str, key: &str) -> Option<String> {
        let path = dir.join("_locales").join(locale).join("messages.json");
        let bytes = BoundedFile::read_regular(&path, Self::MAX_MESSAGES_BYTES).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let object = value.as_object()?;
        let entry = object.get(key).or_else(|| {
            object
                .iter()
                .find(|(candidate, _)| candidate.eq_ignore_ascii_case(key))
                .map(|(_, value)| value)
        })?;
        entry.get("message")?.as_str().map(str::to_string)
    }
}

struct ManifestJson(Value);

impl ManifestJson {
    fn parse(self) -> Result<ExtensionManifest, String> {
        let value = &self.0;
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
        Self::validate_version(&version)?;
        let action = ManifestAction(
            value
                .get("action")
                .or_else(|| value.get("browser_action"))
                .cloned(),
        );
        let (popup, icon) = action.parse()?;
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
        let parsed = ManifestPermissions::parse(value, manifest_version)?;
        Ok(ExtensionManifest {
            manifest_version,
            name,
            version,
            popup,
            icon,
            default_locale,
            permissions: parsed.permissions,
            optional_permissions: parsed.optional_permissions,
            host_permissions: parsed.host_permissions,
            optional_host_permissions: parsed.optional_host_permissions,
        })
    }

    fn validate_version(version: &str) -> Result<(), String> {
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
        Ok(())
    }
}

struct ManifestAction(Option<Value>);

impl ManifestAction {
    fn parse(&self) -> Result<(Option<String>, Option<String>), String> {
        let popup = self
            .0
            .as_ref()
            .and_then(|action| action.get("default_popup"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let icon = self
            .0
            .as_ref()
            .and_then(|action| action.get("default_icon"))
            .and_then(Self::pick_icon);
        if let Some(path) = popup.as_deref() {
            Self::validate_resource_path("popup", path)?;
        }
        if let Some(path) = icon.as_deref() {
            Self::validate_resource_path("icon", path)?;
        }
        Ok((popup, icon))
    }

    fn validate_resource_path(kind: &str, path: &str) -> Result<(), String> {
        if path.is_empty()
            || path.contains('\\')
            || Path::new(path).components().any(|component| {
                !matches!(
                    component,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            })
        {
            return Err(format!("manifest {kind} path is invalid"));
        }
        Ok(())
    }

    fn pick_icon(value: &Value) -> Option<String> {
        if let Some(path) = value.as_str() {
            return Some(path.to_string());
        }
        let map = value.as_object()?;
        let mut best: Option<(u32, String)> = None;
        for (size_key, icon_value) in map {
            let (Ok(size), Some(path)) = (size_key.parse::<u32>(), icon_value.as_str()) else {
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

    fn parse(value: &Value, manifest_version: u32) -> Result<Self, String> {
        let mut permissions = Self::string_array(value, "permissions")?;
        let mut optional_permissions = Self::string_array(value, "optional_permissions")?;
        let mut host_permissions = Self::string_array(value, "host_permissions")?;
        let mut optional_host_permissions = Self::string_array(value, "optional_host_permissions")?;
        if manifest_version == 2 {
            if !host_permissions.is_empty() || !optional_host_permissions.is_empty() {
                return Err("manifest version 2 cannot declare host_permissions fields".into());
            }
            host_permissions.extend(
                permissions
                    .extract_if(.., |permission| {
                        ExtensionMatchPattern::is_candidate(permission)
                    })
                    .collect::<Vec<_>>(),
            );
            optional_host_permissions.extend(
                optional_permissions
                    .extract_if(.., |permission| {
                        ExtensionMatchPattern::is_candidate(permission)
                    })
                    .collect::<Vec<_>>(),
            );
        } else if permissions
            .iter()
            .any(|permission| ExtensionMatchPattern::is_candidate(permission))
            || optional_permissions
                .iter()
                .any(|permission| ExtensionMatchPattern::is_candidate(permission))
        {
            return Err("manifest version 3 host patterns must use host_permissions fields".into());
        }
        for pattern in host_permissions
            .iter()
            .chain(optional_host_permissions.iter())
        {
            ExtensionMatchPattern::parse(pattern)?;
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

    fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
        let Some(value) = value.get(key) else {
            return Ok(Vec::new());
        };
        let values = value
            .as_array()
            .ok_or_else(|| format!("manifest {key} must be an array"))?;
        if values.len() > Self::MAX_PERMISSION_COUNT {
            return Err(format!("manifest {key} exceeds permission count limit"));
        }
        let mut total = 0;
        values
            .iter()
            .map(|entry| {
                let text = entry
                    .as_str()
                    .ok_or_else(|| format!("manifest {key} entries must be strings"))?;
                if text.len() > Self::MAX_PERMISSION_LENGTH {
                    return Err(format!("manifest {key} entry exceeds length limit"));
                }
                total += text.len();
                if total > Self::MAX_PERMISSION_BYTES {
                    return Err(format!("manifest {key} exceeds byte limit"));
                }
                Ok(text.to_string())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mv3_action() {
        let m = ExtensionManifest::parse(
            r#"{
            "manifest_version": 3,
            "name": "uBlock", "version": "1.6",
            "action": { "default_popup": "popup.html", "default_icon": { "16": "i16.png", "32": "i32.png" } }
        }"#,
        )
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
                ExtensionManifest::parse(manifest).is_err(),
                "accepted {manifest}"
            );
        }
    }

    #[test]
    fn parses_api_and_host_permissions() {
        let m = ExtensionManifest::parse(
            r#"{
                "name": "x",
                "version": "1",
                "manifest_version": 3,
                "permissions": ["storage"],
                "optional_permissions": ["history"],
                "host_permissions": ["https://example.com/*"],
                "optional_host_permissions": ["https://optional.example/*"]
            }"#,
        )
        .unwrap();

        assert_eq!(m.permissions, ["storage"]);
        assert_eq!(m.optional_permissions, ["history"]);
        assert_eq!(m.host_permissions, ["https://example.com/*"]);
        assert_eq!(m.optional_host_permissions, ["https://optional.example/*"]);
    }

    #[test]
    fn parses_mv2_host_permissions_from_permissions() {
        let m = ExtensionManifest::parse(
            r#"{
                "manifest_version": 2,
                "name": "x",
                "version": "1",
                "permissions": ["storage", "https://legacy.example/*"],
                "optional_permissions": ["history", "https://legacy-optional.example/*"]
            }"#,
        )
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
        let m = ExtensionManifest::parse(
            r#"{
            "manifest_version": 2,
            "name": "x", "version": "2",
            "browser_action": { "default_popup": "p.html", "default_icon": "icon.png" }
        }"#,
        )
        .unwrap();
        assert_eq!(m.popup.as_deref(), Some("p.html"));
        assert_eq!(m.icon.as_deref(), Some("icon.png"));
    }

    #[test]
    fn no_action_means_no_icon() {
        let m = ExtensionManifest::parse(
            r#"{ "manifest_version": 3, "name": "bg", "version": "1", "icons": { "48": "x.png" } }"#,
        )
        .unwrap();
        assert!(m.popup.is_none());
        assert!(m.icon.is_none());
    }

    #[test]
    fn picks_largest_within_48() {
        let m = ExtensionManifest::parse(
            r#"{ "manifest_version": 3, "name": "x", "version": "1", "action": { "default_icon": { "16": "a.png", "48": "b.png", "128": "c.png" } } }"#,
        )
        .unwrap();
        assert_eq!(m.icon.as_deref(), Some("b.png"));
    }

    #[test]
    fn falls_back_to_largest_above_48() {
        let m = ExtensionManifest::parse(
            r#"{ "manifest_version": 3, "name": "x", "version": "1", "action": { "default_icon": { "64": "a.png", "128": "b.png" } } }"#,
        )
        .unwrap();
        assert_eq!(m.icon.as_deref(), Some("b.png"));
    }

    #[test]
    fn prepare_unpacked_overwrites_mismatched_or_non_string_key() {
        let dir = vmux_test::TestTempDir::new("vmux-ext-manifest").unwrap();
        let manifest_path = dir
            .write_file(
                "manifest.json",
                r#"{"manifest_version":3,"name":"x","version":"1","key":"attacker-key"}"#,
            )
            .unwrap();
        ExtensionManifest::prepare_unpacked(dir.path(), "verified-key", None).unwrap();
        let parsed: Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(
            parsed.get("key").and_then(Value::as_str),
            Some("verified-key")
        );

        std::fs::write(
            &manifest_path,
            r#"{"manifest_version":3,"name":"x","version":"1","key":123}"#,
        )
        .unwrap();
        ExtensionManifest::prepare_unpacked(dir.path(), "verified-key", None).unwrap();
        let parsed: Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(
            parsed.get("key").and_then(Value::as_str),
            Some("verified-key")
        );
    }
}
