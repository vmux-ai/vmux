use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_app::App;

use super::*;

#[test]
fn loads_workspace_root_vmux_toml_with_all_targets_and_publish_catalog() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.ancestors().nth(3).unwrap();
    let config = DxProjectConfig::load(root).unwrap();
    assert!(config.is_workspace());
    assert!(config.uses_macos_app_bundle());
    assert!(config.cef().is_some());
    assert!(!config.publish.crates.is_empty());
    assert!(
        config
            .publish
            .crates
            .iter()
            .any(|spec| spec.name == "vmux_dx" && spec.in_sdk_closure)
    );
}

#[test]
fn loads_minimal_external_vmux_toml_without_cef_or_macos_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("vmux.toml"),
        r#"
[project]
name = "sample_app"
kind = "app"

[targets.desktop]
package = "sample_app"
bin = "sample_app"
"#,
    )
    .unwrap();
    let config = DxProjectConfig::load(root).unwrap();
    assert!(!config.is_workspace());
    assert!(!config.uses_macos_app_bundle());
    assert!(config.cef().is_none());
    assert_eq!(config.desktop_package(), "sample_app");
    assert_eq!(config.desktop_bin(), "sample_app");
}

#[test]
fn loads_package_metadata_vmux_from_cargo_toml() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("Cargo.toml"),
        r#"
[package]
name = "meta_app"
version = "0.1.0"

[package.metadata.vmux.project]
name = "meta_app"

[package.metadata.vmux.targets.desktop]
package = "meta_app"
bin = "meta_bin"
"#,
    )
    .unwrap();
    let config = DxProjectConfig::load(root).unwrap();
    assert_eq!(config.project.name, "meta_app");
    assert_eq!(config.desktop_bin(), "meta_bin");
}

#[test]
fn rejects_invalid_or_incomplete_vmux_toml_with_actionable_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("vmux.toml"), "[project]\nname = \"\"\n").unwrap();
    let empty_name = DxProjectConfig::load(root).unwrap_err().to_string();
    assert!(empty_name.contains("project.name"), "{empty_name}");

    fs::write(
        root.join("vmux.toml"),
        "[project]\nname = \"bad\"\nunknown_key = true\n",
    )
    .unwrap();
    let unknown = DxProjectConfig::load(root).unwrap_err().to_string();
    assert!(unknown.contains("unknown_key"), "{unknown}");

    fs::write(
        root.join("vmux.toml"),
        "[project]\nname = \"bad\"\n[targets.desktop]\npackage = \"bad\"\nbundle_mode = \"macos-app\"\n",
    )
    .unwrap();
    let missing_pkg = DxProjectConfig::load(root).unwrap_err().to_string();
    assert!(missing_pkg.contains("[packaging]"), "{missing_pkg}");
}

struct CountingHook {
    before: Arc<AtomicUsize>,
    verify: Arc<AtomicUsize>,
}

impl DxPackagingHook for CountingHook {
    fn name(&self) -> &'static str {
        "counting"
    }

    fn before_bundle(&self, _context: &PackagingContext) -> Result<()> {
        self.before.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn verify_bundle(&self, _context: &PackagingContext) -> Result<()> {
        self.verify.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[test]
fn client_app_registers_custom_packaging_hooks_on_ecs_world() {
    let before = Arc::new(AtomicUsize::new(0));
    let verify = Arc::new(AtomicUsize::new(0));
    let mut app = App::new();
    app.init_resource::<DxPackagingHooks>();
    app.world_mut()
        .resource_mut::<DxPackagingHooks>()
        .register(CountingHook {
            before: before.clone(),
            verify: verify.clone(),
        });
    let hooks = app.world().resource::<DxPackagingHooks>().clone();
    assert_eq!(hooks.names(), vec!["counting"]);
    let ctx = PackagingContext {
        root: Path::new("/tmp/demo").to_path_buf(),
        target_dir: Path::new("/tmp/demo/target").to_path_buf(),
        profile: "release".into(),
        platform: "desktop".into(),
        config: DxProjectConfig::default(),
    };
    hooks.run_before_bundle(&ctx).unwrap();
    hooks.run_verify_bundle(&ctx).unwrap();
    assert_eq!(before.load(Ordering::Relaxed), 1);
    assert_eq!(verify.load(Ordering::Relaxed), 1);
}
