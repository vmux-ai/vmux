use std::path::{Component, Path};

use serde_json::Value;
use vmux_path::{BoundedRegular, FileCodecError, ScopedPath};

use crate::protocol::{BRIDGE_CHANNEL, KEEPALIVE_CHANNEL};
use crate::storage::RegularAtomicWrite;

use super::template::{RenderedTemplate, WorkerLoaderScript};

pub(crate) struct ExtensionShim;

impl ExtensionShim {
    const PATCH_TEMPLATE: &'static str = include_str!("shim.js");
    const PATCH_FILE: &'static str = "vmux_patch.js";
    const WORKER_LOADER_FILE: &'static str = "vmux_sw.js";
    const PAGE_LOADER: &'static str =
        r#"<script src="/vmux_runtime.js"></script><script src="/vmux_patch.js"></script>"#;
}

pub(crate) struct ShimPatch(pub(crate) &'static str);

impl ShimPatch {
    pub(crate) const DEFAULT: Self = Self(ExtensionShim::PATCH_TEMPLATE);
}

impl TryFrom<ShimPatch> for String {
    type Error = String;

    fn try_from(patch: ShimPatch) -> Result<Self, Self::Error> {
        let replacements = [
            (
                "__VMUX_BRIDGE_CHANNEL__",
                serde_json::to_string(BRIDGE_CHANNEL).map_err(|error| error.to_string())?,
            ),
            (
                "__VMUX_KEEPALIVE_CHANNEL__",
                serde_json::to_string(KEEPALIVE_CHANNEL).map_err(|error| error.to_string())?,
            ),
        ];
        String::try_from(RenderedTemplate {
            source: patch.0,
            replacements: &replacements,
        })
    }
}

pub(crate) struct WorkerLoader<'a> {
    pub(crate) dir: &'a Path,
    pub(crate) runtime_file: &'a str,
}

impl TryFrom<WorkerLoader<'_>> for String {
    type Error = String;

    fn try_from(request: WorkerLoader<'_>) -> Result<Self, Self::Error> {
        let manifest_path = request.dir.join("manifest.json");
        let mut manifest: Value =
            String::try_from(BoundedRegular(manifest_path.as_ref(), 4 * 1024 * 1024))
                .map_err(FileCodecError::Io)
                .and_then(|text| {
                    let raw: &str = &text;
                    ({ serde_json::from_str(raw) }).map_err(FileCodecError::Decode)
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
        let loader = String::try_from(WorkerLoaderScript {
            runtime: request.runtime_file,
            patch: ExtensionShim::PATCH_FILE,
            original,
            loader_file: ExtensionShim::WORKER_LOADER_FILE,
            is_module,
        })?;
        let patch = String::try_from(ShimPatch::DEFAULT)?;
        let patch_path = request.dir.join(ExtensionShim::PATCH_FILE);
        <()>::try_from(RegularAtomicWrite {
            path: &patch_path,
            contents: patch.as_bytes(),
        })?;
        let loader_path = request.dir.join(ExtensionShim::WORKER_LOADER_FILE);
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

pub(crate) struct PageLoader<'a> {
    pub(crate) dir: &'a Path,
    pub(crate) popup: &'a str,
}

impl TryFrom<PageLoader<'_>> for () {
    type Error = String;

    fn try_from(request: PageLoader<'_>) -> Result<Self, Self::Error> {
        if request.popup.is_empty()
            || Path::new(request.popup)
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err("manifest popup path is invalid".into());
        }
        let scoped = ScopedPath::try_from((request.dir, Path::new(request.popup)))
            .map_err(|e| e.to_string())?;
        let html = String::try_from(BoundedRegular(scoped.as_path(), 4 * 1024 * 1024))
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
    use std::fs;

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
            fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
            fs::write(dir.join("vmux_runtime.js"), "runtime").unwrap();
        }

        fn worker(dir: &Path) -> String {
            let raw = fs::read_to_string(dir.join("manifest.json")).unwrap();
            let manifest: Value = serde_json::from_str(&raw).unwrap();
            manifest["background"]["service_worker"]
                .as_str()
                .unwrap()
                .to_string()
        }
    }

    #[test]
    fn classic_worker_loads_runtime_patch_and_original() {
        let dir = vmux_test::TempDir::new("vmux-ext-shim-classic").unwrap();
        ExtensionShim::write_manifest(dir.path(), json!({ "service_worker": "background.js" }));

        let loader_file = String::try_from(WorkerLoader {
            dir: dir.path(),
            runtime_file: "vmux_runtime.js",
        })
        .unwrap();

        assert_eq!(ExtensionShim::worker(dir.path()), loader_file);
        assert_eq!(loader_file, ExtensionShim::WORKER_LOADER_FILE);
        let loader = fs::read_to_string(dir.path().join(loader_file)).unwrap();
        assert!(loader.contains("importScripts(\"vmux_runtime.js\")"));
        assert!(loader.contains("importScripts(\"vmux_patch.js\")"));
        assert!(loader.contains("importScripts(\"background.js\")"));
        assert!(dir.path().join(ExtensionShim::PATCH_FILE).exists());
        let patch = fs::read_to_string(dir.path().join(ExtensionShim::PATCH_FILE)).unwrap();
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
        let patch = String::try_from(ShimPatch::DEFAULT).unwrap();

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
        let dir = vmux_test::TempDir::new("vmux-ext-shim-module").unwrap();
        ExtensionShim::write_manifest(
            dir.path(),
            json!({ "service_worker": "sw/main.js", "type": "module" }),
        );

        let loader_file = String::try_from(WorkerLoader {
            dir: dir.path(),
            runtime_file: "vmux_runtime.js",
        })
        .unwrap();

        let loader = fs::read_to_string(dir.path().join(loader_file)).unwrap();
        let runtime = loader.find("import \"./vmux_runtime.js\"").unwrap();
        let patch = loader.find("import \"./vmux_patch.js\"").unwrap();
        let original = loader.find("import \"./sw/main.js\"").unwrap();
        assert!(runtime < patch && patch < original);
        assert!(!loader.contains("import("));
    }

    #[test]
    fn rejects_extension_without_service_worker() {
        let dir = vmux_test::TempDir::new("vmux-ext-shim-nosw").unwrap();
        ExtensionShim::write_manifest(dir.path(), json!({ "scripts": ["bg.js"] }));

        assert!(
            String::try_from(WorkerLoader {
                dir: dir.path(),
                runtime_file: "vmux_runtime.js",
            })
            .is_err()
        );
        assert!(!dir.path().join(ExtensionShim::PATCH_FILE).exists());
    }

    #[test]
    fn page_loader_runs_before_extension_scripts_and_is_idempotent() {
        let dir = vmux_test::TempDir::new("vmux-ext-shim-page").unwrap();
        let path = dir
            .write_file(
                "popup/index.html",
                "<!doctype html><html><head><script defer src=\"main.js\"></script></head></html>",
            )
            .unwrap();

        <()>::try_from(PageLoader {
            dir: dir.path(),
            popup: "popup/index.html",
        })
        .unwrap();
        <()>::try_from(PageLoader {
            dir: dir.path(),
            popup: "popup/index.html",
        })
        .unwrap();

        let html = fs::read_to_string(path).unwrap();
        assert!(html.find(ExtensionShim::PAGE_LOADER).unwrap() < html.find("main.js").unwrap());
        assert!(html.find("vmux_runtime.js").unwrap() < html.find("vmux_patch.js").unwrap());
        assert_eq!(html.matches(ExtensionShim::PAGE_LOADER).count(), 1);
    }

    #[test]
    fn page_loader_rejects_path_escape() {
        let dir = vmux_test::TempDir::new("vmux-ext-shim-escape").unwrap();

        assert!(
            <()>::try_from(PageLoader {
                dir: dir.path(),
                popup: "../popup.html",
            })
            .is_err()
        );
    }

    #[test]
    fn worker_loader_normalizes_leading_slash_and_encodes_special_chars() {
        let dir = vmux_test::TempDir::new("vmux-ext-shim-slash").unwrap();
        ExtensionShim::write_manifest(
            dir.path(),
            json!({ "service_worker": "/background.js", "type": "module" }),
        );
        let loader_file = String::try_from(WorkerLoader {
            dir: dir.path(),
            runtime_file: "vmux_runtime.js",
        })
        .unwrap();
        let loader = fs::read_to_string(dir.join(loader_file)).unwrap();
        assert!(loader.contains("import \"./background.js\";"));
        assert!(!loader.contains(".//background.js"));

        let quoted_dir = vmux_test::TempDir::new("vmux-ext-shim-quoted").unwrap();
        ExtensionShim::write_manifest(
            quoted_dir.path(),
            json!({ "service_worker": "/sw/my \"worker\".js", "type": "module" }),
        );
        let loader_file = String::try_from(WorkerLoader {
            dir: quoted_dir.path(),
            runtime_file: "vmux_runtime.js",
        })
        .unwrap();
        let loader = fs::read_to_string(quoted_dir.join(loader_file)).unwrap();
        assert!(loader.contains("import \"./sw/my \\\"worker\\\".js\";"));

        let classic_dir = vmux_test::TempDir::new("vmux-ext-shim-classic-quoted").unwrap();
        ExtensionShim::write_manifest(
            classic_dir.path(),
            json!({ "service_worker": "/sw/my \"worker\".js" }),
        );
        let loader_file = String::try_from(WorkerLoader {
            dir: classic_dir.path(),
            runtime_file: "vmux_runtime.js",
        })
        .unwrap();
        let loader = fs::read_to_string(classic_dir.join(loader_file)).unwrap();
        assert!(loader.contains("importScripts(\"sw/my \\\"worker\\\".js\");"));
    }

    #[test]
    fn worker_loader_rejects_invalid_and_escaped_paths() {
        for bad_path in ["", "/", "../escape.js", "/vmux_sw.js"] {
            let dir = vmux_test::TempDir::new("vmux-ext-shim-bad").unwrap();
            ExtensionShim::write_manifest(dir.path(), json!({ "service_worker": bad_path }));
            assert!(
                String::try_from(WorkerLoader {
                    dir: dir.path(),
                    runtime_file: "vmux_runtime.js",
                })
                .is_err(),
                "expected rejection for {bad_path:?}"
            );
        }
    }
}
