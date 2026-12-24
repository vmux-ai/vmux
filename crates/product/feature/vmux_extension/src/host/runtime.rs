use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use vmux_path::{AtomicFile, BoundedFile};

use crate::filesystem::FileStore;
use crate::protocol::{
    BRIDGE_CHANNEL, BRIDGE_CONTEXT_ID, BRIDGE_MAX_FRAME_SIZE, BRIDGE_MAX_MESSAGE_SIZE,
    BRIDGE_PROTOCOL_VERSION, KEEPALIVE_CHANNEL,
};
use crate::{ExtensionManifest, snapshot};

use super::shim::ExtensionShim;
use super::template::Template;

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedRuntime {
    pub extension_id: String,
    pub dir: PathBuf,
    pub runtime_hash: String,
    pub source_hash: String,
    pub permissions: Vec<String>,
    pub optional_permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    pub optional_host_permissions: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub granted_host_permissions: Vec<String>,
}

#[cfg(test)]
impl PreparedRuntime {
    pub(crate) fn fixture(extension_id: &str, runtime_hash: &str) -> Self {
        Self {
            extension_id: extension_id.into(),
            dir: PathBuf::from("current"),
            runtime_hash: runtime_hash.into(),
            source_hash: "source-hash".into(),
            permissions: Vec::new(),
            optional_permissions: Vec::new(),
            host_permissions: Vec::new(),
            optional_host_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            granted_host_permissions: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PrepareRuntimeError {
    Corrupt(String),
    Infrastructure(String),
}

#[derive(serde::Serialize)]
pub(crate) struct BridgeConfig {
    pub endpoint: String,
    pub extension: String,
    pub profile: String,
    pub token: String,
    pub conformance: bool,
}

impl PreparedRuntime {
    const WORKER_TEMPLATE: &str = include_str!("runtime/worker.js");
    const CONTENT_SCRIPT: &str = include_str!("runtime/content.js");
    const CONTENT_SCRIPT_FILE: &str = "vmux_content.js";
    const BRIDGE_HTML: &str = include_str!("runtime/bridge.html");

    pub(crate) fn prepare(
        source_root: &Path,
        runtime_store_root: &Path,
        profile: &str,
        entry: &snapshot::ExtEntry,
    ) -> Result<Self, PrepareRuntimeError> {
        let expected_source = FileStore::source_dir(source_root, &entry.id, &entry.version);
        let source = if expected_source.exists() {
            expected_source
        } else {
            FileStore::migrate_legacy_package(
                source_root,
                &entry.id,
                &entry.version,
                &entry.source_hash,
            )
            .map_err(PrepareRuntimeError::Infrastructure)?
        };
        let source_hash =
            FileStore::source_hash(&source).map_err(PrepareRuntimeError::Infrastructure)?;
        if !entry.source_hash.is_empty() && source_hash != entry.source_hash {
            return Err(PrepareRuntimeError::Corrupt(format!(
                "source hash mismatch for {}",
                entry.id
            )));
        }

        let worker_source = Self::worker_source().map_err(PrepareRuntimeError::Infrastructure)?;
        let infra = PrepareRuntimeError::Infrastructure;
        let runtime_hash = Self::runtime_hash(&source_hash, &worker_source).map_err(infra)?;
        let runtime_root = FileStore::runtime_dir(runtime_store_root, profile, &entry.id);
        std::fs::create_dir_all(&runtime_root).map_err(|error| infra(error.to_string()))?;
        let temp_dir = runtime_root.join(format!("current-{runtime_hash}.tmp"));
        let final_dir = runtime_root.join("current");
        if temp_dir.exists() {
            std::fs::remove_dir_all(&temp_dir).map_err(|error| infra(error.to_string()))?;
        }
        Self::copy_tree(&source, &temp_dir).map_err(infra)?;
        if let Some(key) = entry.public_key_b64.as_deref() {
            ExtensionManifest::prepare_unpacked(&temp_dir, key, entry.popup.as_deref())
                .map_err(infra)?;
        }
        AtomicFile::write(temp_dir.join("vmux_runtime.js"), worker_source.as_bytes())
            .map_err(|error| infra(error.to_string()))?;
        AtomicFile::write(
            temp_dir.join("vmux_bridge.html"),
            Self::BRIDGE_HTML.as_bytes(),
        )
        .map_err(|error| infra(error.to_string()))?;
        Self::install_content_script(&temp_dir).map_err(infra)?;
        let loader =
            ExtensionShim::install_worker_loader(&temp_dir, "vmux_runtime.js").map_err(infra)?;
        if let Some(popup) = entry.popup.as_deref() {
            ExtensionShim::install_page_loader(&temp_dir, popup).map_err(infra)?;
        }
        Self::validate(&temp_dir, &loader).map_err(infra)?;
        if final_dir.exists() {
            std::fs::remove_dir_all(&final_dir).map_err(|error| infra(error.to_string()))?;
        }
        std::fs::rename(&temp_dir, &final_dir).map_err(|error| infra(error.to_string()))?;
        <()>::try_from(RuntimeSiblingCleanup {
            root: runtime_root,
            keep: final_dir.clone(),
        })
        .map_err(infra)?;

        let grants = entry.grants_for(profile);
        Ok(Self {
            extension_id: entry.id.clone(),
            dir: final_dir,
            runtime_hash,
            source_hash,
            permissions: entry.permissions.clone(),
            optional_permissions: entry.optional_permissions.clone(),
            host_permissions: entry.host_permissions.clone(),
            optional_host_permissions: entry.optional_host_permissions.clone(),
            granted_permissions: grants.permissions,
            granted_host_permissions: grants.host_permissions,
        })
    }

    fn worker_source() -> Result<String, String> {
        Template::new(Self::WORKER_TEMPLATE).render(&[
            (
                "__VMUX_BRIDGE_CHANNEL__",
                serde_json::to_string(BRIDGE_CHANNEL).map_err(|error| error.to_string())?,
            ),
            (
                "__VMUX_KEEPALIVE_CHANNEL__",
                serde_json::to_string(KEEPALIVE_CHANNEL).map_err(|error| error.to_string())?,
            ),
        ])
    }

    fn install_content_script(dir: &Path) -> Result<(), String> {
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            BoundedFile::read_decoded_str(&manifest_path, MAX_MANIFEST_BYTES, |s| {
                serde_json::from_str(s)
            })
            .map_err(|error| error.to_string())?;
        let Some(content_scripts) = manifest
            .get_mut("content_scripts")
            .and_then(Value::as_array_mut)
        else {
            return Ok(());
        };
        let mut installed = false;
        for content_script in content_scripts {
            let Some(scripts) = content_script.get_mut("js").and_then(Value::as_array_mut) else {
                continue;
            };
            if scripts
                .iter()
                .any(|script| script.as_str() == Some(Self::CONTENT_SCRIPT_FILE))
            {
                continue;
            }
            scripts.insert(0, Value::String(Self::CONTENT_SCRIPT_FILE.to_string()));
            installed = true;
        }
        if !installed {
            return Ok(());
        }
        AtomicFile::write(
            dir.join(Self::CONTENT_SCRIPT_FILE),
            Self::CONTENT_SCRIPT.as_bytes(),
        )
        .map_err(|error| error.to_string())?;
        AtomicFile::write_encoded(manifest_path, &manifest, serde_json::to_vec_pretty)
            .map_err(|error| error.to_string())
    }

    fn runtime_hash(source_hash: &str, worker_source: &str) -> Result<String, String> {
        let mut hasher = Sha256::new();
        hasher.update(source_hash.as_bytes());
        hasher.update(worker_source.as_bytes());
        hasher.update(Self::CONTENT_SCRIPT.as_bytes());
        hasher.update(Self::BRIDGE_HTML.as_bytes());
        hasher.update(ExtensionShim::patch_source()?.as_bytes());
        Ok(format!("{:x}", hasher.finalize()))
    }

    fn copy_tree(source: &Path, destination: &Path) -> Result<(), String> {
        std::fs::create_dir_all(destination).map_err(|error| error.to_string())?;
        for entry in std::fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let file_type = entry.file_type().map_err(|error| error.to_string())?;
            let target = destination.join(entry.file_name());
            if file_type.is_dir() {
                Self::copy_tree(&entry.path(), &target)?;
            } else if file_type.is_file() {
                std::fs::copy(entry.path(), target).map_err(|error| error.to_string())?;
            } else {
                return Err(format!(
                    "unsupported extension source entry: {}",
                    entry.path().display()
                ));
            }
        }
        Ok(())
    }

    fn validate(dir: &Path, loader: &str) -> Result<(), String> {
        let manifest: Value =
            BoundedFile::read_decoded_str(dir.join("manifest.json"), MAX_MANIFEST_BYTES, |s| {
                serde_json::from_str(s)
            })
            .map_err(|error| error.to_string())?;
        if !manifest.is_object() {
            return Err("runtime manifest is not an object".into());
        }
        if !dir.join(loader).is_file() {
            return Err("runtime worker loader is missing".into());
        }
        let has_content_scripts = manifest
            .get("content_scripts")
            .and_then(Value::as_array)
            .is_some_and(|content_scripts| {
                content_scripts.iter().any(|content_script| {
                    content_script
                        .get("js")
                        .and_then(Value::as_array)
                        .is_some_and(|scripts| !scripts.is_empty())
                })
            });
        if has_content_scripts && !dir.join(Self::CONTENT_SCRIPT_FILE).is_file() {
            return Err("runtime content script is missing".into());
        }
        Ok(())
    }
}

struct RuntimeSiblingCleanup {
    root: PathBuf,
    keep: PathBuf,
}

impl TryFrom<RuntimeSiblingCleanup> for () {
    type Error = String;

    fn try_from(cleanup: RuntimeSiblingCleanup) -> Result<Self, Self::Error> {
        for entry in std::fs::read_dir(&cleanup.root).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path == cleanup.keep {
                continue;
            }
            if path.is_dir() {
                std::fs::remove_dir_all(&path).map_err(|error| error.to_string())?;
            } else {
                std::fs::remove_file(&path).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}

impl BridgeConfig {
    const BRIDGE_TEMPLATE: &str = include_str!("runtime/bridge.js");

    pub(crate) fn source(&self) -> Result<String, String> {
        let mut replacements = Self::protocol_replacements()?;
        replacements.push((
            "__VMUX_BRIDGE_CONFIG__",
            serde_json::to_string(self).map_err(|error| error.to_string())?,
        ));
        Template::new(Self::BRIDGE_TEMPLATE).render(&replacements)
    }

    fn protocol_replacements() -> Result<Vec<(&'static str, String)>, String> {
        Ok(vec![
            (
                "__VMUX_BRIDGE_CHANNEL__",
                serde_json::to_string(BRIDGE_CHANNEL).map_err(|error| error.to_string())?,
            ),
            (
                "__VMUX_KEEPALIVE_CHANNEL__",
                serde_json::to_string(KEEPALIVE_CHANNEL).map_err(|error| error.to_string())?,
            ),
            (
                "__VMUX_BRIDGE_CONTEXT_ID__",
                serde_json::to_string(BRIDGE_CONTEXT_ID).map_err(|error| error.to_string())?,
            ),
            (
                "__VMUX_BRIDGE_PROTOCOL_VERSION__",
                BRIDGE_PROTOCOL_VERSION.to_string(),
            ),
            (
                "__VMUX_BRIDGE_MAX_FRAME_SIZE__",
                BRIDGE_MAX_FRAME_SIZE.to_string(),
            ),
            (
                "__VMUX_BRIDGE_MAX_MESSAGE_SIZE__",
                BRIDGE_MAX_MESSAGE_SIZE.to_string(),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn prepares_classic_worker_without_mutating_source() {
        let root = TestTempDir::new("vmux-ext-rt-classic").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = FileStore::source_dir(root.path(), id, version);
        std::fs::create_dir_all(&source).unwrap();
        let original_manifest = format!(
            r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
        );
        std::fs::write(source.join("manifest.json"), &original_manifest).unwrap();
        std::fs::write(source.join("background.js"), "original worker").unwrap();
        let entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: FileStore::source_hash(&source).unwrap(),
            ..Default::default()
        };

        let prepared =
            PreparedRuntime::prepare(root.path(), root.path(), "personal", &entry).unwrap();

        assert!(prepared.dir.starts_with(FileStore::runtime_dir(
            root.path(),
            "personal",
            &entry.id
        )));
        assert_eq!(prepared.dir.file_name().unwrap(), "current");
        assert_eq!(
            std::fs::read_to_string(source.join("manifest.json")).unwrap(),
            original_manifest
        );
        let generated: Value = serde_json::from_str(
            &std::fs::read_to_string(prepared.dir.join("manifest.json")).unwrap(),
        )
        .unwrap();
        let worker = generated["background"]["service_worker"].as_str().unwrap();
        let loader = std::fs::read_to_string(prepared.dir.join(worker)).unwrap();
        assert!(loader.contains("importScripts(\"vmux_runtime.js\")"));
        assert!(loader.contains("importScripts(\"vmux_patch.js\")"));
        assert!(loader.contains("importScripts(\"background.js\")"));
        assert!(prepared.dir.join("vmux_bridge.html").exists());
        assert!(!prepared.dir.join("vmux_bridge.js").exists());
        assert!(
            std::fs::read_to_string(prepared.dir.join("vmux_runtime.js"))
                .unwrap()
                .contains("__vmux_extension_keepalive_v1")
        );
        let bridge = BridgeConfig {
            endpoint: "ws://127.0.0.1:1".to_string(),
            extension: entry.id.clone(),
            profile: "personal".to_string(),
            token: "token".to_string(),
            conformance: false,
        }
        .source()
        .unwrap();
        assert!(bridge.contains("pulseWorker"));
        assert!(bridge.contains("CLOSE_POLICY_ERROR = 4008"));
        assert!(!bridge.contains(", 1002,"));
        assert!(!bridge.contains(", 1008,"));
        assert!(!bridge.contains(", 1009,"));
        assert!(!bridge.contains(", 1013,"));
        assert!(!bridge.contains("__VMUX_"));
    }

    #[test]
    fn prepares_runtime_outside_shared_package_store() {
        let root = TestTempDir::new("vmux-ext-rt-store").unwrap();
        let runtime_store = TestTempDir::new("vmux-ext-rt-out").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = FileStore::source_dir(root.path(), id, version);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
            ),
        )
        .unwrap();
        std::fs::write(source.join("background.js"), "original worker").unwrap();
        let entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: FileStore::source_hash(&source).unwrap(),
            ..Default::default()
        };

        let prepared =
            PreparedRuntime::prepare(root.path(), runtime_store.path(), "personal", &entry)
                .unwrap();

        assert!(prepared.dir.starts_with(FileStore::runtime_dir(
            runtime_store.path(),
            "personal",
            &entry.id
        )));
        assert!(!prepared.dir.starts_with(root.path().join("runtime")));
    }

    #[test]
    fn prepares_module_worker_with_static_imports_in_order() {
        let root = TestTempDir::new("vmux-ext-rt-module").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = FileStore::source_dir(root.path(), id, version);
        std::fs::create_dir_all(source.join("sw")).unwrap();
        std::fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"sw/main.js", "type": "module"}}}}"#
            ),
        )
        .unwrap();
        std::fs::write(source.join("sw/main.js"), "original worker").unwrap();
        let entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: FileStore::source_hash(&source).unwrap(),
            ..Default::default()
        };

        let prepared =
            PreparedRuntime::prepare(root.path(), root.path(), "personal", &entry).unwrap();

        let generated: Value = serde_json::from_str(
            &std::fs::read_to_string(prepared.dir.join("manifest.json")).unwrap(),
        )
        .unwrap();
        let worker = generated["background"]["service_worker"].as_str().unwrap();
        let loader = std::fs::read_to_string(prepared.dir.join(worker)).unwrap();
        let runtime = loader.find("import \"./vmux_runtime.js\"").unwrap();
        let patch = loader.find("import \"./vmux_patch.js\"").unwrap();
        let original = loader.find("import \"./sw/main.js\"").unwrap();
        assert!(runtime < patch && patch < original);
        assert!(!loader.contains("import("));
    }

    #[test]
    fn prepends_message_retry_to_static_content_scripts() {
        let root = TestTempDir::new("vmux-ext-rt-retry").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = FileStore::source_dir(root.path(), id, version);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
            ),
        )
        .unwrap();
        std::fs::write(source.join("background.js"), "original worker").unwrap();
        let mut entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: FileStore::source_hash(&source).unwrap(),
            ..Default::default()
        };
        std::fs::write(
            source.join("manifest.json"),
            r#"{
                "manifest_version": 3,
                "name": "test",
                "version": "1.0",
                "background": { "service_worker": "background.js" },
                "content_scripts": [
                    { "matches": ["<all_urls>"], "js": ["first.js", "second.js"] },
                    { "matches": ["<all_urls>"], "css": ["style.css"] }
                ]
            }"#,
        )
        .unwrap();
        entry.source_hash = FileStore::source_hash(&source).unwrap();

        let prepared =
            PreparedRuntime::prepare(root.path(), root.path(), "personal", &entry).unwrap();

        let generated: Value = serde_json::from_str(
            &std::fs::read_to_string(prepared.dir.join("manifest.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            generated["content_scripts"][0]["js"],
            serde_json::json!([
                PreparedRuntime::CONTENT_SCRIPT_FILE,
                "first.js",
                "second.js"
            ])
        );
        assert!(generated["content_scripts"][1].get("js").is_none());
        let retry =
            std::fs::read_to_string(prepared.dir.join(PreparedRuntime::CONTENT_SCRIPT_FILE))
                .unwrap();
        assert!(retry.contains("Receiving end does not exist"));
        assert!(retry.contains("sendCallback(args, callback, attempt + 1)"));
        assert!(retry.contains("sendPromise(args, attempt + 1)"));
        assert!(retry.contains("__vmuxSenderUrl"));
        let worker = std::fs::read_to_string(prepared.dir.join("vmux_runtime.js")).unwrap();
        assert!(worker.contains("senderWithTab(message, sender, useLastTab)"));
        assert!(worker.contains("triggerAutofillScriptInjection"));
        assert!(worker.contains("normalizePortSender(port)"));
        assert!(worker.contains("endsWith(\"-message-connector\")"));
        assert!(retry.contains("nativeSetTimeout(resolve, 1000)"));
    }

    #[test]
    fn injects_page_shim_before_popup_application() {
        let root = TestTempDir::new("vmux-ext-rt-popup").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = FileStore::source_dir(root.path(), id, version);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
            ),
        )
        .unwrap();
        std::fs::write(source.join("background.js"), "original worker").unwrap();
        let mut entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: FileStore::source_hash(&source).unwrap(),
            ..Default::default()
        };
        entry.popup = Some("popup/index.html".into());
        std::fs::create_dir_all(source.join("popup")).unwrap();
        std::fs::write(
            source.join("popup/index.html"),
            "<!doctype html><html><head><script defer src=\"main.js\"></script></head></html>",
        )
        .unwrap();
        entry.source_hash = FileStore::source_hash(&source).unwrap();

        let prepared =
            PreparedRuntime::prepare(root.path(), root.path(), "personal", &entry).unwrap();

        let popup = std::fs::read_to_string(prepared.dir.join("popup/index.html")).unwrap();
        assert!(popup.find("/vmux_runtime.js").unwrap() < popup.find("/vmux_patch.js").unwrap());
        assert!(popup.find("/vmux_patch.js").unwrap() < popup.find("main.js").unwrap());
    }
}
