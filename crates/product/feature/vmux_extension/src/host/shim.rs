use std::path::{Component, Path};

use serde_json::Value;
use vmux_path::{BoundedFile, ScopedPath};

use crate::filesystem::RegularAtomicWrite;
use crate::protocol::{BRIDGE_CHANNEL, KEEPALIVE_CHANNEL};

use super::template::Template;

pub(crate) struct ExtensionShim<'a>(pub(crate) &'a Path);

impl<'a> ExtensionShim<'a> {
    const PATCH_TEMPLATE: &'static str = include_str!("shim.js");
    const PATCH_FILE: &'static str = "vmux_patch.js";
    const WORKER_LOADER_FILE: &'static str = "vmux_sw.js";
    const PAGE_LOADER: &'static str =
        r#"<script src="/vmux_runtime.js"></script><script src="/vmux_patch.js"></script>"#;

    pub(crate) fn patch_source() -> Result<String, String> {
        ShimPatch::DEFAULT.render()
    }

    pub(crate) fn install_worker_loader(
        directory: &'a Path,
        runtime_file: &str,
    ) -> Result<String, String> {
        WorkerLoader(Self(directory).0).install(runtime_file)
    }

    pub(crate) fn install_page_loader(directory: &'a Path, popup: &str) -> Result<(), String> {
        PageLoader(Self(directory).0).install(popup)
    }
}

pub(crate) struct ShimPatch(pub(crate) &'static str);

impl ShimPatch {
    pub(crate) const DEFAULT: Self = Self(ExtensionShim::PATCH_TEMPLATE);

    pub(crate) fn render(&self) -> Result<String, String> {
        Template::new(self.0).render(&[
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
}

pub(crate) struct WorkerLoader<'a>(pub(crate) &'a Path);

impl WorkerLoader<'_> {
    pub(crate) fn install(&self, runtime_file: &str) -> Result<String, String> {
        let manifest_path = self.0.join("manifest.json");
        let mut manifest: Value =
            BoundedFile::read_decoded_str(&manifest_path, 4 * 1024 * 1024, |raw| {
                serde_json::from_str(raw)
            })
            .map_err(|e| e.to_string())?;
        let background = manifest
            .get_mut("background")
            .and_then(Value::as_object_mut)
            .ok_or("manifest has no background object")?;
        let original = background
            .get("service_worker")
            .and_then(Value::as_str)
            .ok_or("manifest has no background service worker")?;
        let is_module = background.get("type").and_then(Value::as_str) == Some("module");
        let loader = Template::render_worker_loader(
            runtime_file,
            ExtensionShim::PATCH_FILE,
            original,
            ExtensionShim::WORKER_LOADER_FILE,
            is_module,
        )?;
        let patch = ShimPatch::DEFAULT.render()?;
        let patch_path = self.0.join(ExtensionShim::PATCH_FILE);
        <()>::try_from(RegularAtomicWrite {
            path: &patch_path,
            contents: patch.as_bytes(),
        })?;
        let loader_path = self.0.join(ExtensionShim::WORKER_LOADER_FILE);
        <()>::try_from(RegularAtomicWrite {
            path: &loader_path,
            contents: loader.as_bytes(),
        })?;
        background.insert(
            "service_worker".into(),
            Value::String(ExtensionShim::WORKER_LOADER_FILE.into()),
        );
        let body = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
        <()>::try_from(RegularAtomicWrite {
            path: &manifest_path,
            contents: body.as_bytes(),
        })?;
        Ok(ExtensionShim::WORKER_LOADER_FILE.into())
    }
}

pub(crate) struct PageLoader<'a>(pub(crate) &'a Path);

impl PageLoader<'_> {
    pub(crate) fn install(&self, popup: &str) -> Result<(), String> {
        if popup.is_empty()
            || Path::new(popup)
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err("manifest popup path is invalid".into());
        }
        let scoped = ScopedPath::resolve(self.0, Path::new(popup)).map_err(|e| e.to_string())?;
        let html = BoundedFile::read_regular_to_string(scoped.as_path(), 4 * 1024 * 1024)
            .map_err(|e| e.to_string())?;
        if html.contains(ExtensionShim::PAGE_LOADER) {
            return Ok(());
        }
        let patched = html.split_once("<head>").map_or_else(
            || format!("{}{html}", ExtensionShim::PAGE_LOADER),
            |(before, after)| format!("{before}<head>{}{after}", ExtensionShim::PAGE_LOADER),
        );
        <()>::try_from(RegularAtomicWrite {
            path: scoped.as_path(),
            contents: patched.as_bytes(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    impl ExtensionShim<'_> {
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
        let dir = vmux_test::TestTempDir::new("vmux-ext-shim-classic").unwrap();
        ExtensionShim::write_manifest(dir.path(), json!({ "service_worker": "background.js" }));

        let loader_file = WorkerLoader(dir.path()).install("vmux_runtime.js").unwrap();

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
        let patch = ShimPatch::DEFAULT.render().unwrap();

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
        let dir = vmux_test::TestTempDir::new("vmux-ext-shim-module").unwrap();
        ExtensionShim::write_manifest(
            dir.path(),
            json!({ "service_worker": "sw/main.js", "type": "module" }),
        );

        let loader_file = WorkerLoader(dir.path()).install("vmux_runtime.js").unwrap();

        let loader = std::fs::read_to_string(dir.path().join(loader_file)).unwrap();
        let runtime = loader.find("import \"./vmux_runtime.js\"").unwrap();
        let patch = loader.find("import \"./vmux_patch.js\"").unwrap();
        let original = loader.find("import \"./sw/main.js\"").unwrap();
        assert!(runtime < patch && patch < original);
        assert!(!loader.contains("import("));
    }

    #[test]
    fn rejects_extension_without_service_worker() {
        let dir = vmux_test::TestTempDir::new("vmux-ext-shim-nosw").unwrap();
        ExtensionShim::write_manifest(dir.path(), json!({ "scripts": ["bg.js"] }));

        assert!(WorkerLoader(dir.path()).install("vmux_runtime.js").is_err());
        assert!(!dir.path().join(ExtensionShim::PATCH_FILE).exists());
    }

    #[test]
    fn page_loader_runs_before_extension_scripts_and_is_idempotent() {
        let dir = vmux_test::TestTempDir::new("vmux-ext-shim-page").unwrap();
        let path = dir
            .write_file(
                "popup/index.html",
                "<!doctype html><html><head><script defer src=\"main.js\"></script></head></html>",
            )
            .unwrap();

        PageLoader(dir.path()).install("popup/index.html").unwrap();
        PageLoader(dir.path()).install("popup/index.html").unwrap();

        let html = std::fs::read_to_string(path).unwrap();
        assert!(html.find(ExtensionShim::PAGE_LOADER).unwrap() < html.find("main.js").unwrap());
        assert!(html.find("vmux_runtime.js").unwrap() < html.find("vmux_patch.js").unwrap());
        assert_eq!(html.matches(ExtensionShim::PAGE_LOADER).count(), 1);
    }

    #[test]
    fn page_loader_rejects_path_escape() {
        let dir = vmux_test::TestTempDir::new("vmux-ext-shim-escape").unwrap();

        assert!(PageLoader(dir.path()).install("../popup.html").is_err());
    }

    #[test]
    fn worker_loader_normalizes_leading_slash_and_encodes_special_chars() {
        let dir = vmux_test::TestTempDir::new("vmux-ext-shim-slash").unwrap();
        ExtensionShim::write_manifest(
            dir.path(),
            json!({ "service_worker": "/background.js", "type": "module" }),
        );
        let loader_file = WorkerLoader(dir.path()).install("vmux_runtime.js").unwrap();
        let loader = std::fs::read_to_string(dir.join(loader_file)).unwrap();
        assert!(loader.contains("import \"./background.js\";"));
        assert!(!loader.contains(".//background.js"));

        let quoted_dir = vmux_test::TestTempDir::new("vmux-ext-shim-quoted").unwrap();
        ExtensionShim::write_manifest(
            quoted_dir.path(),
            json!({ "service_worker": "/sw/my \"worker\".js", "type": "module" }),
        );
        let loader_file = WorkerLoader(quoted_dir.path())
            .install("vmux_runtime.js")
            .unwrap();
        let loader = std::fs::read_to_string(quoted_dir.join(loader_file)).unwrap();
        assert!(loader.contains("import \"./sw/my \\\"worker\\\".js\";"));

        let classic_dir = vmux_test::TestTempDir::new("vmux-ext-shim-classic-quoted").unwrap();
        ExtensionShim::write_manifest(
            classic_dir.path(),
            json!({ "service_worker": "/sw/my \"worker\".js" }),
        );
        let loader_file = WorkerLoader(classic_dir.path())
            .install("vmux_runtime.js")
            .unwrap();
        let loader = std::fs::read_to_string(classic_dir.join(loader_file)).unwrap();
        assert!(loader.contains("importScripts(\"sw/my \\\"worker\\\".js\");"));
    }

    #[test]
    fn worker_loader_rejects_invalid_and_escaped_paths() {
        for bad_path in ["", "/", "../escape.js", "/vmux_sw.js"] {
            let dir = vmux_test::TestTempDir::new("vmux-ext-shim-bad").unwrap();
            ExtensionShim::write_manifest(dir.path(), json!({ "service_worker": bad_path }));
            assert!(
                WorkerLoader(dir.path()).install("vmux_runtime.js").is_err(),
                "expected rejection for {bad_path:?}"
            );
        }
    }
}
