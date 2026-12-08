use std::fs;
use std::path::Path;

use bevy_app::App;

use super::*;

#[test]
fn loads_workspace_root_vmux_toml_with_all_targets_and_publish_catalog() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.ancestors().nth(3).unwrap();
    let config = DxProjectConfig::load(root).unwrap();
    assert!(crate::project_config::DxProjectConfigOps(&config).is_workspace());
    assert_eq!(
        crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle(),
        cfg!(target_os = "macos")
    );
    assert!(
        crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle_for_host(true)
    );
    assert!(
        !crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle_for_host(false)
    );
    assert!(
        crate::project_config::DxProjectConfigOps(&config)
            .cef()
            .is_some()
    );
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
    assert!(!crate::project_config::DxProjectConfigOps(&config).is_workspace());
    assert!(!crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle());
    assert!(
        crate::project_config::DxProjectConfigOps(&config)
            .cef()
            .is_none()
    );
    assert_eq!(
        crate::project_config::DxProjectConfigOps(&config).desktop_package(),
        "sample_app"
    );
    assert_eq!(
        crate::project_config::DxProjectConfigOps(&config).desktop_bin(),
        "sample_app"
    );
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
    assert_eq!(
        crate::project_config::DxProjectConfigOps(&config).desktop_bin(),
        "meta_bin"
    );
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

fn test_verify_hook(trigger: On<VerifyBundleHook>, mut outcomes: Query<&mut PackagingHookOutcome>) {
    let event = trigger.event();
    if let Ok(mut outcome) = outcomes.get_mut(event.entity) {
        super::hooks::PackagingHookOutcomeMut(&mut outcome)
            .record_error(format!("verified:{}", event.context.platform));
    }
}

#[test]
fn client_app_registers_custom_packaging_hook_observers_on_ecs_world() {
    let mut app = App::new();
    app.add_observer(test_verify_hook);
    let entity = app.world_mut().spawn(PackagingHookOutcome::default()).id();
    let context = PackagingContext {
        root: Path::new("/tmp/demo").to_path_buf(),
        target_dir: Path::new("/tmp/demo/target").to_path_buf(),
        profile: "release".into(),
        platform: "desktop".into(),
        config: DxProjectConfig::default(),
    };
    app.world_mut()
        .trigger(VerifyBundleHook { entity, context });
    app.update();
    let outcome = app.world().get::<PackagingHookOutcome>(entity).unwrap();
    assert!(!super::hooks::PackagingHookOutcomeOps(outcome).is_ok());
    assert_eq!(outcome.errors, vec!["verified:desktop"]);
}
