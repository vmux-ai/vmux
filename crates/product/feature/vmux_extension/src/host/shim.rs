use crate::protocol::{BRIDGE_CHANNEL, KEEPALIVE_CHANNEL};
use serde_json::Value;
use std::path::{Component, Path};

use super::template::Template;

pub(crate) struct ExtensionShim;

impl ExtensionShim {
    const PATCH_TEMPLATE: &str = include_str!("shim.js");
    const PATCH_FILE: &str = "vmux_patch.js";
    const WORKER_LOADER_FILE: &str = "vmux_sw.js";
    const PAGE_LOADER: &str =
        r#"<script src="/vmux_runtime.js"></script><script src="/vmux_patch.js"></script>"#;

    pub(crate) fn patch_source() -> Result<String, String> {
        Template::new(Self::PATCH_TEMPLATE).render(&[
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

    pub(crate) fn install_worker_loader(
        directory: &Path,
        runtime_file: &str,
    ) -> Result<String, String> {
        let manifest_path = directory.join("manifest.json");
        let raw = crate::driver::fs::ExtensionFsIo::read_to_string(&manifest_path)
            .map_err(|error| error.to_string())?;
        let mut manifest: Value = serde_json::from_str(&raw).map_err(|error| error.to_string())?;
        let background = manifest
            .get_mut("background")
            .and_then(Value::as_object_mut)
            .ok_or("manifest has no background object")?;
        let original = background
            .get("service_worker")
            .and_then(Value::as_str)
            .ok_or("manifest has no background service worker")?;
        let mut paths = [runtime_file, Self::PATCH_FILE, original];
        for path in &mut paths {
            while let Some(rest) = path.strip_prefix('/').or_else(|| path.strip_prefix("./")) {
                *path = rest;
            }
            if path.is_empty()
                || Path::new(path)
                    .components()
                    .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
            {
                return Err("manifest service worker path is invalid".into());
            }
        }
        let [runtime_path, patch_path, original_path] = paths;
        if original_path == Self::WORKER_LOADER_FILE
            || original_path == patch_path
            || original_path == runtime_path
        {
            return Err("manifest service worker is already generated".into());
        }
        let is_module = background.get("type").and_then(Value::as_str) == Some("module");
        let patch_source = Self::patch_source()?;
        let loader_file = Self::WORKER_LOADER_FILE.to_string();
        let mut loader = String::new();
        for path in paths {
            let encoded = if is_module {
                serde_json::to_string(&format!("./{path}"))
            } else {
                serde_json::to_string(path)
            }
            .map_err(|error| error.to_string())?;
            if is_module {
                loader.push_str(&format!("import {encoded};\n"));
            } else {
                loader.push_str(&format!("importScripts({encoded});\n"));
            }
        }
        crate::driver::fs::ExtensionFsIo::write(directory.join(Self::PATCH_FILE), patch_source)
            .map_err(|error| error.to_string())?;
        crate::driver::fs::ExtensionFsIo::write(directory.join(&loader_file), loader)
            .map_err(|error| error.to_string())?;
        background.insert("service_worker".into(), Value::String(loader_file.clone()));
        crate::driver::fs::ExtensionFsIo::write(
            manifest_path,
            serde_json::to_string_pretty(&manifest).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        Ok(loader_file)
    }

    pub(crate) fn install_page_loader(directory: &Path, popup: &str) -> Result<(), String> {
        if popup.is_empty()
            || Path::new(popup)
                .components()
                .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
        {
            return Err("manifest popup path is invalid".into());
        }
        let path = directory.join(popup);
        let html = crate::driver::fs::ExtensionFsIo::read_to_string(&path)
            .map_err(|error| error.to_string())?;
        if html.contains(Self::PAGE_LOADER) {
            return Ok(());
        }
        let patched = if let Some(index) = html.find("<head>") {
            let index = index + "<head>".len();
            format!("{}{}{}", &html[..index], Self::PAGE_LOADER, &html[index..])
        } else {
            format!("{}{html}", Self::PAGE_LOADER)
        };
        crate::driver::fs::ExtensionFsIo::write(path, patched).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    impl ExtensionShim {
        fn write_manifest(dir: &Path, background: Value) {
            let manifest = json!({
                "manifest_version": 3,
                "name": "t",
                "version": "1.0",
                "background": background,
            });
            std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
            std::fs::write(dir.join("vmux_runtime.js"), "runtime").unwrap();
        }

        fn worker(dir: &Path) -> String {
            let raw = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
            let manifest: Value = serde_json::from_str(&raw).unwrap();
            manifest["background"]["service_worker"]
                .as_str()
                .unwrap()
                .to_string()
        }
    }

    #[test]
    fn classic_worker_loads_runtime_patch_and_original() {
        let dir = tempfile::tempdir().unwrap();
        ExtensionShim::write_manifest(dir.path(), json!({ "service_worker": "background.js" }));

        let loader_file =
            ExtensionShim::install_worker_loader(dir.path(), "vmux_runtime.js").unwrap();

        assert_eq!(ExtensionShim::worker(dir.path()), loader_file);
        assert_eq!(loader_file, ExtensionShim::WORKER_LOADER_FILE);
        let loader = std::fs::read_to_string(dir.path().join(loader_file)).unwrap();
        assert!(loader.contains("importScripts(\"vmux_runtime.js\")"));
        assert!(loader.contains("importScripts(\"vmux_patch.js\")"));
        assert!(loader.contains("importScripts(\"background.js\")"));
        assert!(dir.path().join(ExtensionShim::PATCH_FILE).exists());
        let patch = std::fs::read_to_string(dir.path().join(ExtensionShim::PATCH_FILE)).unwrap();
        assert!(patch.contains("message.channel === BRIDGE_CHANNEL"));
        assert!(patch.contains("capture(message, sender)"));
        for method in [
            "get",
            "getCurrent",
            "getLastFocused",
            "getAll",
            "create",
            "update",
            "remove",
        ] {
            assert!(patch.contains(&format!("windowRequest(\"{method}\"")));
        }
        for event in [
            "onCreated",
            "onRemoved",
            "onFocusChanged",
            "onBoundsChanged",
        ] {
            assert!(patch.contains(&format!("patchWindowEvent(\"{event}\")")));
        }
        assert!(patch.contains("WINDOW_ID_NONE"));
        assert!(patch.contains("WINDOW_ID_CURRENT"));
        assert!(patch.contains("normalizeTabWindowIds"));
        assert!(patch.contains("tabMatchesQuery"));
        assert!(patch.contains("knownWindows.length"));
        assert!(patch.contains("typeof result === \"undefined\" ? useFallback() : result"));
        assert!(!patch.contains("self.clients.openWindow"));
        assert!(!patch.contains("openPopout(info)"));
        assert!(patch.contains("event.addListener = function"));
    }

    #[test]
    fn windows_namespace_is_fully_shimmed() {
        let patch = ExtensionShim::patch_source().unwrap();

        for member in [
            "WINDOW_ID_NONE",
            "WINDOW_ID_CURRENT",
            "c.windows.get =",
            "c.windows.getCurrent =",
            "c.windows.getLastFocused =",
            "c.windows.getAll =",
            "c.windows.create =",
            "c.windows.update =",
            "c.windows.remove =",
            "onCreated",
            "onRemoved",
            "onFocusChanged",
            "onBoundsChanged",
            "globalThis.close = function",
            "tabMatchesQuery",
        ] {
            assert!(patch.contains(member));
        }
    }

    #[test]
    fn module_worker_uses_ordered_static_imports() {
        let dir = tempfile::tempdir().unwrap();
        ExtensionShim::write_manifest(
            dir.path(),
            json!({ "service_worker": "sw/main.js", "type": "module" }),
        );

        let loader_file =
            ExtensionShim::install_worker_loader(dir.path(), "vmux_runtime.js").unwrap();

        let loader = std::fs::read_to_string(dir.path().join(loader_file)).unwrap();
        let runtime = loader.find("import \"./vmux_runtime.js\"").unwrap();
        let patch = loader.find("import \"./vmux_patch.js\"").unwrap();
        let original = loader.find("import \"./sw/main.js\"").unwrap();
        assert!(runtime < patch && patch < original);
        assert!(!loader.contains("import("));
    }

    #[test]
    fn rejects_extension_without_service_worker() {
        let dir = tempfile::tempdir().unwrap();
        ExtensionShim::write_manifest(dir.path(), json!({ "scripts": ["bg.js"] }));

        assert!(ExtensionShim::install_worker_loader(dir.path(), "vmux_runtime.js").is_err());
        assert!(!dir.path().join(ExtensionShim::PATCH_FILE).exists());
    }

    #[test]
    fn page_loader_runs_before_extension_scripts_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("popup")).unwrap();
        let path = dir.path().join("popup/index.html");
        std::fs::write(
            &path,
            "<!doctype html><html><head><script defer src=\"main.js\"></script></head></html>",
        )
        .unwrap();

        ExtensionShim::install_page_loader(dir.path(), "popup/index.html").unwrap();
        ExtensionShim::install_page_loader(dir.path(), "popup/index.html").unwrap();

        let html = std::fs::read_to_string(path).unwrap();
        assert!(html.find(ExtensionShim::PAGE_LOADER).unwrap() < html.find("main.js").unwrap());
        assert!(html.find("vmux_runtime.js").unwrap() < html.find("vmux_patch.js").unwrap());
        assert_eq!(html.matches(ExtensionShim::PAGE_LOADER).count(), 1);
    }

    #[test]
    fn page_loader_rejects_path_escape() {
        let dir = tempfile::tempdir().unwrap();

        assert!(ExtensionShim::install_page_loader(dir.path(), "../popup.html").is_err());
    }

    #[test]
    fn worker_loader_normalizes_leading_slash_and_encodes_special_chars() {
        let dir = tempfile::tempdir().unwrap();
        ExtensionShim::write_manifest(
            dir.path(),
            json!({ "service_worker": "/background.js", "type": "module" }),
        );
        let loader_file =
            ExtensionShim::install_worker_loader(dir.path(), "vmux_runtime.js").unwrap();
        let loader = std::fs::read_to_string(dir.path().join(loader_file)).unwrap();
        assert!(loader.contains("import \"./background.js\";"));
        assert!(!loader.contains(".//background.js"));

        let quoted_dir = tempfile::tempdir().unwrap();
        ExtensionShim::write_manifest(
            quoted_dir.path(),
            json!({ "service_worker": "/sw/my \"worker\".js", "type": "module" }),
        );
        let loader_file =
            ExtensionShim::install_worker_loader(quoted_dir.path(), "vmux_runtime.js").unwrap();
        let loader = std::fs::read_to_string(quoted_dir.path().join(loader_file)).unwrap();
        assert!(loader.contains("import \"./sw/my \\\"worker\\\".js\";"));

        let classic_dir = tempfile::tempdir().unwrap();
        ExtensionShim::write_manifest(
            classic_dir.path(),
            json!({ "service_worker": "/sw/my \"worker\".js" }),
        );
        let loader_file =
            ExtensionShim::install_worker_loader(classic_dir.path(), "vmux_runtime.js").unwrap();
        let loader = std::fs::read_to_string(classic_dir.path().join(loader_file)).unwrap();
        assert!(loader.contains("importScripts(\"sw/my \\\"worker\\\".js\");"));
    }

    #[test]
    fn worker_loader_rejects_invalid_and_escaped_paths() {
        for bad_path in ["", "/", "../escape.js", "/vmux_sw.js"] {
            let dir = tempfile::tempdir().unwrap();
            ExtensionShim::write_manifest(dir.path(), json!({ "service_worker": bad_path }));
            assert!(
                ExtensionShim::install_worker_loader(dir.path(), "vmux_runtime.js").is_err(),
                "expected rejection for {bad_path:?}"
            );
        }
    }
}
