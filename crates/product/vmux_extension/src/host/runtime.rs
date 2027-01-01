use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use vmux_path::{
    AtomicEncoded, AtomicPublication, BoundedRegular, DirectoryEntries, DirectoryTreeCreated,
    DirectoryTreeRemoved, EntryRenamed, FileCodecError, FileRemoved,
};

use crate::filesystem::{LegacyPackageMigration, RuntimeDir, SourceDigest, SourceDir};
use crate::manifest::PrepareUnpackedManifest;
use crate::protocol::{
    BRIDGE_CHANNEL, BRIDGE_CONTEXT_ID, BRIDGE_MAX_FRAME_SIZE, BRIDGE_MAX_MESSAGE_SIZE,
    BRIDGE_PROTOCOL_VERSION, KEEPALIVE_CHANNEL,
};
use crate::snapshot;
use crate::storage::DirectoryTreeCopy;

use super::shim::{PageLoader, ShimPatch, WorkerLoader};
use super::template::RenderedTemplate;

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
}

pub(crate) struct PrepareRuntimeRequest<'a> {
    pub(crate) source_root: &'a Path,
    pub(crate) runtime_store_root: &'a Path,
    pub(crate) profile: &'a str,
    pub(crate) entry: &'a snapshot::ExtEntry,
}

impl TryFrom<PrepareRuntimeRequest<'_>> for PreparedRuntime {
    type Error = PrepareRuntimeError;

    fn try_from(request: PrepareRuntimeRequest<'_>) -> Result<Self, Self::Error> {
        let entry = request.entry;
        let expected_source =
            PathBuf::from(SourceDir(request.source_root, &entry.id, &entry.version));
        let source = if expected_source.exists() {
            expected_source
        } else {
            PathBuf::try_from(LegacyPackageMigration {
                root: request.source_root,
                id: &entry.id,
                version: &entry.version,
                expected_source_hash: &entry.source_hash,
            })
            .map_err(PrepareRuntimeError::Infrastructure)?
        };
        let source_hash =
            String::try_from(SourceDigest(&source)).map_err(PrepareRuntimeError::Infrastructure)?;
        if !entry.source_hash.is_empty() && source_hash != entry.source_hash {
            return Err(PrepareRuntimeError::Corrupt(format!(
                "source hash mismatch for {}",
                entry.id
            )));
        }

        let infra = PrepareRuntimeError::Infrastructure;
        let to_infra = |error: io::Error| infra(error.to_string());
        let worker_replacements = [
            (
                "__VMUX_BRIDGE_CHANNEL__",
                serde_json::to_string(BRIDGE_CHANNEL).map_err(|e| infra(e.to_string()))?,
            ),
            (
                "__VMUX_KEEPALIVE_CHANNEL__",
                serde_json::to_string(KEEPALIVE_CHANNEL).map_err(|e| infra(e.to_string()))?,
            ),
        ];
        let worker_source = String::try_from(RenderedTemplate {
            source: PreparedRuntime::WORKER_TEMPLATE,
            replacements: &worker_replacements,
        })
        .map_err(infra)?;
        let patch_source = String::try_from(ShimPatch::DEFAULT).map_err(infra)?;
        let mut hasher = Sha256::new();
        hasher.update(source_hash.as_bytes());
        hasher.update(worker_source.as_bytes());
        hasher.update(PreparedRuntime::CONTENT_SCRIPT.as_bytes());
        hasher.update(PreparedRuntime::BRIDGE_HTML.as_bytes());
        hasher.update(patch_source.as_bytes());
        let runtime_hash = format!("{:x}", hasher.finalize());

        let runtime_root = PathBuf::from(RuntimeDir(
            request.runtime_store_root,
            request.profile,
            &entry.id,
        ));
        DirectoryTreeCreated::try_from(runtime_root.as_path()).map_err(to_infra)?;
        let temp_dir = runtime_root.join(format!("current-{runtime_hash}.tmp"));
        let final_dir = runtime_root.join("current");
        if temp_dir.exists() {
            DirectoryTreeRemoved::try_from(temp_dir.as_path()).map_err(to_infra)?;
        }
        <()>::try_from(DirectoryTreeCopy {
            source: &source,
            destination: &temp_dir,
            kind: "extension source",
        })
        .map_err(infra)?;
        <()>::try_from(StageRuntimeFiles {
            dir: &temp_dir,
            entry,
            worker_source: &worker_source,
        })
        .map_err(infra)?;
        if final_dir.exists() {
            DirectoryTreeRemoved::try_from(final_dir.as_path()).map_err(to_infra)?;
        }
        EntryRenamed::try_from((temp_dir.as_path(), final_dir.as_path())).map_err(to_infra)?;
        <()>::try_from(RuntimeSiblingCleanup {
            root: runtime_root,
            keep: final_dir.clone(),
        })
        .map_err(infra)?;

        let grants = entry
            .approved_grants
            .get(request.profile)
            .cloned()
            .unwrap_or_default();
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
}

struct StageRuntimeFiles<'a> {
    dir: &'a Path,
    entry: &'a snapshot::ExtEntry,
    worker_source: &'a str,
}

impl TryFrom<StageRuntimeFiles<'_>> for () {
    type Error = String;

    fn try_from(stage: StageRuntimeFiles<'_>) -> Result<Self, Self::Error> {
        if let Some(key) = stage.entry.public_key_b64.as_deref() {
            <()>::try_from(PrepareUnpackedManifest {
                dir: stage.dir,
                key_b64: key,
            })?;
        }
        AtomicPublication::from((
            (stage.dir.join("vmux_runtime.js")).as_ref(),
            stage.worker_source.as_bytes(),
        ))
        .result
        .map_err(|error| error.to_string())?;
        AtomicPublication::from((
            (stage.dir.join("vmux_bridge.html")).as_ref(),
            PreparedRuntime::BRIDGE_HTML.as_bytes(),
        ))
        .result
        .map_err(|error| error.to_string())?;
        <()>::try_from(InstalledContentScript(stage.dir))?;
        let loader = String::try_from(WorkerLoader {
            dir: stage.dir,
            runtime_file: "vmux_runtime.js",
        })?;
        if let Some(popup) = stage.entry.popup.as_deref() {
            <()>::try_from(PageLoader {
                dir: stage.dir,
                popup,
            })?;
        }
        <()>::try_from(ValidatedRuntimeDir {
            dir: stage.dir,
            loader: &loader,
        })
    }
}

struct InstalledContentScript<'a>(&'a Path);

impl TryFrom<InstalledContentScript<'_>> for () {
    type Error = String;

    fn try_from(
        InstalledContentScript(dir): InstalledContentScript<'_>,
    ) -> Result<Self, Self::Error> {
        let manifest_path = dir.join("manifest.json");
        let mut manifest: Value =
            String::try_from(BoundedRegular(manifest_path.as_ref(), MAX_MANIFEST_BYTES))
                .map_err(FileCodecError::Io)
                .and_then(|text| {
                    let s: &str = &text;
                    ({ serde_json::from_str(s) }).map_err(FileCodecError::Decode)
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
                .any(|script| script.as_str() == Some(PreparedRuntime::CONTENT_SCRIPT_FILE))
            {
                continue;
            }
            scripts.insert(
                0,
                Value::String(PreparedRuntime::CONTENT_SCRIPT_FILE.to_string()),
            );
            installed = true;
        }
        if !installed {
            return Ok(());
        }
        AtomicPublication::from((
            (dir.join(PreparedRuntime::CONTENT_SCRIPT_FILE)).as_ref(),
            PreparedRuntime::CONTENT_SCRIPT.as_bytes(),
        ))
        .result
        .map_err(|error| error.to_string())?;
        AtomicEncoded::try_from((manifest_path.as_ref(), &manifest, serde_json::to_vec_pretty))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

struct ValidatedRuntimeDir<'a> {
    dir: &'a Path,
    loader: &'a str,
}

impl TryFrom<ValidatedRuntimeDir<'_>> for () {
    type Error = String;

    fn try_from(check: ValidatedRuntimeDir<'_>) -> Result<Self, Self::Error> {
        let manifest: Value = String::try_from(BoundedRegular(
            (check.dir.join("manifest.json")).as_ref(),
            MAX_MANIFEST_BYTES,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|text| {
            let s: &str = &text;
            (serde_json::from_str(s)).map_err(FileCodecError::Decode)
        })
        .map_err(|error| error.to_string())?;
        if !manifest.is_object() {
            return Err("runtime manifest is not an object".into());
        }
        if !check.dir.join(check.loader).is_file() {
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
        if has_content_scripts
            && !check
                .dir
                .join(PreparedRuntime::CONTENT_SCRIPT_FILE)
                .is_file()
        {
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
        for entry in DirectoryEntries::try_from(cleanup.root.as_path())
            .map_err(|error| error.to_string())?
            .0
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path == cleanup.keep {
                continue;
            }
            if path.is_dir() {
                DirectoryTreeRemoved::try_from(path.as_path())
                    .map_err(|error| error.to_string())?;
            } else {
                FileRemoved::try_from(path.as_path()).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}

impl BridgeConfig {
    const BRIDGE_TEMPLATE: &str = include_str!("runtime/bridge.js");
}

impl TryFrom<&BridgeConfig> for String {
    type Error = String;

    fn try_from(config: &BridgeConfig) -> Result<Self, Self::Error> {
        let replacements = [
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
            (
                "__VMUX_BRIDGE_CONFIG__",
                serde_json::to_string(config).map_err(|error| error.to_string())?,
            ),
        ];
        String::try_from(RenderedTemplate {
            source: BridgeConfig::BRIDGE_TEMPLATE,
            replacements: &replacements,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn prepares_classic_worker_without_mutating_source() {
        let root = TempDir::new("vmux-ext-rt-classic").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = PathBuf::from(SourceDir(root.path(), id, version));
        fs::create_dir_all(&source).unwrap();
        let original_manifest = format!(
            r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
        );
        fs::write(source.join("manifest.json"), &original_manifest).unwrap();
        fs::write(source.join("background.js"), "original worker").unwrap();
        let entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: String::try_from(SourceDigest(&source)).unwrap(),
            ..Default::default()
        };

        let prepared = PreparedRuntime::try_from(PrepareRuntimeRequest {
            source_root: root.path(),
            runtime_store_root: root.path(),
            profile: "personal",
            entry: &entry,
        })
        .unwrap();

        assert!(prepared.dir.starts_with(PathBuf::from(RuntimeDir(
            root.path(),
            "personal",
            &entry.id
        ))));
        assert_eq!(prepared.dir.file_name().unwrap(), "current");
        assert_eq!(
            fs::read_to_string(source.join("manifest.json")).unwrap(),
            original_manifest
        );
        let generated: Value =
            serde_json::from_str(&fs::read_to_string(prepared.dir.join("manifest.json")).unwrap())
                .unwrap();
        let worker = generated["background"]["service_worker"].as_str().unwrap();
        let loader = fs::read_to_string(prepared.dir.join(worker)).unwrap();
        assert!(loader.contains("importScripts(\"vmux_runtime.js\")"));
        assert!(loader.contains("importScripts(\"vmux_patch.js\")"));
        assert!(loader.contains("importScripts(\"background.js\")"));
        assert!(prepared.dir.join("vmux_bridge.html").exists());
        assert!(!prepared.dir.join("vmux_bridge.js").exists());
        assert!(
            fs::read_to_string(prepared.dir.join("vmux_runtime.js"))
                .unwrap()
                .contains("__vmux_extension_keepalive_v1")
        );
        let bridge = String::try_from(&BridgeConfig {
            endpoint: "ws://127.0.0.1:1".to_string(),
            extension: entry.id.clone(),
            profile: "personal".to_string(),
            token: "token".to_string(),
            conformance: false,
        })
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
        let root = TempDir::new("vmux-ext-rt-store").unwrap();
        let runtime_store = TempDir::new("vmux-ext-rt-out").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = PathBuf::from(SourceDir(root.path(), id, version));
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
            ),
        )
        .unwrap();
        fs::write(source.join("background.js"), "original worker").unwrap();
        let entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: String::try_from(SourceDigest(&source)).unwrap(),
            ..Default::default()
        };

        let prepared = PreparedRuntime::try_from(PrepareRuntimeRequest {
            source_root: root.path(),
            runtime_store_root: runtime_store.path(),
            profile: "personal",
            entry: &entry,
        })
        .unwrap();

        assert!(prepared.dir.starts_with(PathBuf::from(RuntimeDir(
            runtime_store.path(),
            "personal",
            &entry.id
        ))));
        assert!(!prepared.dir.starts_with(root.path().join("runtime")));
    }

    #[test]
    fn prepares_module_worker_with_static_imports_in_order() {
        let root = TempDir::new("vmux-ext-rt-module").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = PathBuf::from(SourceDir(root.path(), id, version));
        fs::create_dir_all(source.join("sw")).unwrap();
        fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"sw/main.js", "type": "module"}}}}"#
            ),
        )
        .unwrap();
        fs::write(source.join("sw/main.js"), "original worker").unwrap();
        let entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: String::try_from(SourceDigest(&source)).unwrap(),
            ..Default::default()
        };

        let prepared = PreparedRuntime::try_from(PrepareRuntimeRequest {
            source_root: root.path(),
            runtime_store_root: root.path(),
            profile: "personal",
            entry: &entry,
        })
        .unwrap();

        let generated: Value =
            serde_json::from_str(&fs::read_to_string(prepared.dir.join("manifest.json")).unwrap())
                .unwrap();
        let worker = generated["background"]["service_worker"].as_str().unwrap();
        let loader = fs::read_to_string(prepared.dir.join(worker)).unwrap();
        let runtime = loader.find("import \"./vmux_runtime.js\"").unwrap();
        let patch = loader.find("import \"./vmux_patch.js\"").unwrap();
        let original = loader.find("import \"./sw/main.js\"").unwrap();
        assert!(runtime < patch && patch < original);
        assert!(!loader.contains("import("));
    }

    #[test]
    fn prepends_message_retry_to_static_content_scripts() {
        let root = TempDir::new("vmux-ext-rt-retry").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = PathBuf::from(SourceDir(root.path(), id, version));
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
            ),
        )
        .unwrap();
        fs::write(source.join("background.js"), "original worker").unwrap();
        let mut entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: String::try_from(SourceDigest(&source)).unwrap(),
            ..Default::default()
        };
        fs::write(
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
        entry.source_hash = String::try_from(SourceDigest(&source)).unwrap();

        let prepared = PreparedRuntime::try_from(PrepareRuntimeRequest {
            source_root: root.path(),
            runtime_store_root: root.path(),
            profile: "personal",
            entry: &entry,
        })
        .unwrap();

        let generated: Value =
            serde_json::from_str(&fs::read_to_string(prepared.dir.join("manifest.json")).unwrap())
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
            fs::read_to_string(prepared.dir.join(PreparedRuntime::CONTENT_SCRIPT_FILE)).unwrap();
        assert!(retry.contains("Receiving end does not exist"));
        assert!(retry.contains("sendCallback(args, callback, attempt + 1)"));
        assert!(retry.contains("sendPromise(args, attempt + 1)"));
        assert!(retry.contains("__vmuxSenderUrl"));
        let worker = fs::read_to_string(prepared.dir.join("vmux_runtime.js")).unwrap();
        assert!(worker.contains("senderWithTab(message, sender, useLastTab)"));
        assert!(worker.contains("triggerAutofillScriptInjection"));
        assert!(worker.contains("normalizePortSender(port)"));
        assert!(worker.contains("endsWith(\"-message-connector\")"));
        assert!(retry.contains("nativeSetTimeout(resolve, 1000)"));
    }

    #[test]
    fn injects_page_shim_before_popup_application() {
        let root = TempDir::new("vmux-ext-rt-popup").unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let version = "1.0";
        let source = PathBuf::from(SourceDir(root.path(), id, version));
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("manifest.json"),
            format!(
                r#"{{"manifest_version":3,"name":"test","version":"{version}","background":{{"service_worker":"background.js"}}}}"#
            ),
        )
        .unwrap();
        fs::write(source.join("background.js"), "original worker").unwrap();
        let mut entry = snapshot::ExtEntry {
            id: id.into(),
            name: "test".into(),
            version: version.into(),
            enabled: true,
            source_hash: String::try_from(SourceDigest(&source)).unwrap(),
            ..Default::default()
        };
        entry.popup = Some("popup/index.html".into());
        fs::create_dir_all(source.join("popup")).unwrap();
        fs::write(
            source.join("popup/index.html"),
            "<!doctype html><html><head><script defer src=\"main.js\"></script></head></html>",
        )
        .unwrap();
        entry.source_hash = String::try_from(SourceDigest(&source)).unwrap();

        let prepared = PreparedRuntime::try_from(PrepareRuntimeRequest {
            source_root: root.path(),
            runtime_store_root: root.path(),
            profile: "personal",
            entry: &entry,
        })
        .unwrap();

        let popup = fs::read_to_string(prepared.dir.join("popup/index.html")).unwrap();
        assert!(popup.find("/vmux_runtime.js").unwrap() < popup.find("/vmux_patch.js").unwrap());
        assert!(popup.find("/vmux_patch.js").unwrap() < popup.find("main.js").unwrap());
    }
}
