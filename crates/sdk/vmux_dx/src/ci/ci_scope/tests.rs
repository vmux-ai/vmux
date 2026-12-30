use std::fs;
use std::process::Command;

use super::comparison::Comparison;
use super::package::Package;
use super::selection::ScopeArguments;
use super::*;

impl Workspace {
    fn fixture_config() -> crate::project_config::DxProjectConfig {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        crate::project_config::DxProjectConfig::load(root).unwrap()
    }

    fn fixture() -> Self {
        let mut workspace = Self::parse(
            Path::new("/repo"),
            concat!(
                "leaf\0/repo/crates/product/feature/leaf/Cargo.toml\0consumer\0",
                "consumer\0/repo/crates/product/feature/consumer/Cargo.toml\0leaf\0",
                "app\0/repo/crates/product/app/app/Cargo.toml\0consumer\0",
                "unrelated\0/repo/crates/product/feature/leaf-extra/Cargo.toml\0\0",
                "vmux_desktop\0/repo/crates/product/app/vmux_desktop/Cargo.toml\0app\0",
            ),
        )
        .unwrap();
        workspace.config = Self::fixture_config();
        workspace
    }
}

#[test]
fn policy_ledger_inputs_do_not_expand_the_production_dependency_graph() {
    let mut workspace = Workspace::fixture();
    workspace.packages.push(Package {
        name: "vmux_dx".into(),
        directory: "crates/sdk/vmux_dx".into(),
        dependencies: BTreeSet::new(),
    });
    for package in &mut workspace.packages {
        if package.name == "unrelated" {
            package.dependencies.insert("vmux_dx".into());
        }
    }
    for path in [
        "architecture.ron",
        "ecs-policy.ron",
        "crates/ecs-policy.ron",
        "crates/product/feature/leaf/ecs-policy.ron",
        "crates/sdk/vmux_dx/ecs-policy.ron",
        "crates/sdk/vmux_macro/ecs-policy.ron",
        "crates/product/app/vmux_desktop/ecs-policy.ron",
        "patches/bevy_window-0.20.1/ecs-policy.ron",
        "tests/sdk/core/ecs-policy.ron",
        "website/ecs-policy.ron",
        "scripts/ecs-policy.ron",
    ] {
        let policy = workspace.select(&[path.into()]).unwrap();
        assert_eq!(policy.lint, BTreeSet::from(["vmux_dx".into()]), "{path}");
        assert!(!policy.workspace, "{path}");
        assert!(!policy.lean, "{path}");
    }
    for path in [
        "other/architecture.ron",
        "other/ecs-policy.ron",
        "crates/product/feature/leaf/src/ecs-policy.ron",
        "website/nested/ecs-policy.ron",
    ] {
        assert!(!PolicyPath::from(Path::new(path)).0, "{path}");
    }
    let policy = workspace.select(&["ecs-policy.ron".into()]).unwrap();
    assert_eq!(policy.lint, BTreeSet::from(["vmux_dx".into()]));
    assert!(policy.packages.is_empty());
    assert!(!policy.workspace);
    assert!(!policy.lean);
    let feature = workspace
        .select(&[
            "ecs-policy.ron".into(),
            "crates/product/feature/leaf/src/lib.rs".into(),
        ])
        .unwrap();
    assert_eq!(feature.packages, BTreeSet::from(["leaf".into()]));
    let mut lint = feature.packages.clone();
    lint.insert("vmux_dx".into());
    assert_eq!(feature.lint, lint);
    assert!(!feature.workspace);
    assert!(!feature.lean);
    for path in ["crates/sdk/vmux_macro/src/lib.rs", "other-policy.ron"] {
        assert!(
            workspace
                .select(&["ecs-policy.ron".into(), path.into()])
                .is_err(),
            "{path}"
        );
    }
    assert!(
        Workspace::fixture()
            .select(&["ecs-policy.ron".into()])
            .is_err()
    );
    for package in &mut workspace.packages {
        if package.name == "vmux_dx" {
            package.directory = "crates/product/feature/foreign-policy".into();
        }
    }
    assert!(workspace.select(&["ecs-policy.ron".into()]).is_err());
}

#[test]
fn independent_website_inputs_run_policy_without_rebuilding_product_consumers() {
    let mut workspace = Workspace::fixture();
    workspace.packages.push(Package {
        name: "vmux_dx".into(),
        directory: "crates/sdk/vmux_dx".into(),
        dependencies: BTreeSet::new(),
    });
    for path in [
        "website/src/app.rs",
        "website/build.rs",
        "website/Cargo.toml",
        "website/Cargo.lock",
        "patches/cargo-packager/src/package/mod.rs",
        "patches/cargo-packager/src/package/dmg/mod.rs",
    ] {
        let selected = workspace
            .select(&[path.into(), "website/ecs-policy.ron".into()])
            .unwrap();
        assert_eq!(selected.lint, BTreeSet::from(["vmux_dx".into()]), "{path}");
        assert!(!selected.workspace, "{path}");
        assert!(!selected.lean, "{path}");
    }
    assert!(
        workspace
            .select(&["website/public/updates.json".into()])
            .unwrap()
            .packages
            .is_empty()
    );
    workspace.packages.push(Package {
        name: "site".into(),
        directory: "website".into(),
        dependencies: BTreeSet::new(),
    });
    let selected = workspace.select(&["website/src/app.rs".into()]).unwrap();
    assert_eq!(selected.packages, BTreeSet::from(["site".into()]));
    assert_eq!(
        workspace
            .select(&["website/build.rs".into()])
            .unwrap()
            .packages,
        BTreeSet::from(["site".into()])
    );
}

#[test]
fn feature_changes_select_the_owning_target_without_downstream_test_targets() {
    let selection = Workspace::fixture()
        .select(&["crates/product/feature/leaf/src/lib.rs".into()])
        .unwrap();
    assert_eq!(selection.packages, BTreeSet::from(["leaf".into()]));
    assert!(!selection.workspace);
    assert!(!selection.lean);
}

#[test]
fn package_prefixes_do_not_capture_a_sibling_with_a_similar_name() {
    let selection = Workspace::fixture()
        .select(&[
            "crates/product/feature/leaf-extra/src/lib.rs".into(),
            "docs/ux/terminal.md".into(),
        ])
        .unwrap();
    assert_eq!(selection.packages, BTreeSet::from(["unrelated".into()]));
    assert!(!selection.workspace);
}

#[test]
fn member_manifests_build_scripts_and_core_sources_select_only_their_own_target() {
    let mut workspace = Workspace::fixture();
    for package in &mut workspace.packages {
        if package.name == "leaf" {
            package.directory = "crates/sdk/vmux_ecs".into();
        }
    }
    for path in [
        "crates/sdk/vmux_ecs/src/lib.rs",
        "crates/sdk/vmux_ecs/Cargo.toml",
        "crates/sdk/vmux_ecs/build.rs",
    ] {
        let selection = workspace.select(&[path.into()]).unwrap();
        assert!(!selection.workspace, "{path}");
        assert_eq!(
            selection.packages,
            BTreeSet::from(["leaf".into()]),
            "{path}"
        );
        assert!(!selection.lint.contains("unrelated"), "{path}");
    }
}

#[test]
fn removed_dependency_edges_remain_inputs_without_selecting_consumer_targets() {
    let mut workspace = Workspace::fixture();
    for package in &mut workspace.packages {
        if package.name == "consumer" {
            package.dependencies.clear();
        }
    }
    let inherited: toml::Value =
        toml::from_str("[workspace.dependencies]\nrenamed = { package = 'leaf', version = '1' }")
            .unwrap();
    workspace.previous.push(
        Package::try_from((
            Path::new("crates/product/feature/consumer/Cargo.toml"),
            "[package]\nname = 'consumer'\n[dependencies]\nrenamed.workspace = true\n[target.'cfg(unix)'.build-dependencies]\nbuild_alias = { package = 'leaf', version = '1' }\n[dev-dependencies]\ndev_alias = { package = 'unrelated', version = '1' }",
            &inherited,
        ))
        .unwrap(),
    );
    let selection = workspace
        .select(&["crates/product/feature/leaf/src/lib.rs".into()])
        .unwrap();
    assert_eq!(selection.packages, BTreeSet::from(["leaf".into()]));
    assert_eq!(
        workspace.dependencies(BTreeSet::from(["consumer".into()])),
        BTreeSet::from(["consumer".into(), "leaf".into(), "unrelated".into()])
    );
}

#[test]
fn renamed_and_deleted_packages_never_become_invalid_cargo_arguments() {
    let mut workspace = Workspace::fixture();
    let old = workspace.packages.remove(0);
    workspace.previous.push(old);
    workspace.packages.push(Package {
        name: "renamed".into(),
        directory: "crates/product/feature/leaf".into(),
        dependencies: BTreeSet::new(),
    });
    let files = ["crates/product/feature/leaf/Cargo.toml".into()];
    assert_eq!(
        workspace.select(&files).unwrap().packages,
        BTreeSet::from(["renamed".into()])
    );
    workspace.packages.pop();
    let selection = workspace.select(&files).unwrap();
    assert!(!selection.workspace);
    assert!(selection.packages.is_empty());
    assert!(!selection.lint.contains("leaf"));
    let mut workspace = Workspace::fixture();
    let desktop = workspace.packages.pop().unwrap();
    workspace.previous.push(desktop);
    let selection = workspace
        .select(&["crates/product/app/vmux_desktop/Cargo.toml".into()])
        .unwrap();
    assert!(selection.packages.is_empty());
    assert!(!selection.lean);
}

#[cfg(test)]
impl Scope {
    fn fixture() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let repository = Self {
            root: temporary.path().canonicalize().unwrap(),
            _temporary: Some(temporary),
        };
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        repository.write(
            "vmux.toml",
            &fs::read_to_string(repo_root.join("vmux.toml")).unwrap(),
        );
        repository.write("Cargo.toml", "[workspace]\nmembers = ['crates/product/app/*', 'crates/product/feature/*', 'crates/product/vmux_*', 'crates/sdk/*']\nresolver = '3'");
        for (name, directory) in [
            ("portable", "sdk"),
            ("renderer", "sdk"),
            ("unrelated", "sdk"),
            ("vmux_mcp", "sdk"),
            ("vmux_project", "sdk"),
            ("vmux_extension", "product/feature"),
            ("vmux_layout", "product/feature"),
            ("vmux_flex", "sdk"),
            ("vmux_api", "sdk"),
            ("vmux_lsp", "sdk"),
            ("vmux_macro", "sdk"),
            ("vmux_profile", "sdk"),
            ("vmux_feature", "sdk"),
        ] {
            repository.package(name, directory, &[], &[]);
        }
        repository.package(
            "vmux_ecs",
            "sdk",
            &[("records", &[])],
            &[("portable", "../portable", "")],
        );
        repository.write("crates/product/feature/vmux_extension/src/core.rs", "");
        repository.package(
            "vmux_app",
            "product",
            &[
                ("contracts", &["dep:vmux_ecs"]),
                ("host", &["dep:portable"]),
                ("daemon", &["dep:vmux_session"]),
                ("mcp", &["dep:vmux_mcp"]),
                ("account-local", &["dep:portable"]),
                ("jobs", &["dep:vmux_ecs"]),
                ("desktop", &["dep:renderer"]),
            ],
            &[
                ("vmux_ecs", "../../sdk/vmux_ecs", "optional = true"),
                ("portable", "../../sdk/portable", "optional = true"),
                ("renderer", "../../sdk/renderer", "optional = true"),
                (
                    "vmux_session",
                    "../feature/vmux_session",
                    "optional = true, default-features = false",
                ),
                ("vmux_mcp", "../../sdk/vmux_mcp", "optional = true"),
            ],
        );
        repository.package(
            "vmux_session",
            "product/feature",
            &[("default", &["dep:renderer"])],
            &[
                ("vmux_ecs", "../../../sdk/vmux_ecs", ""),
                ("renderer", "../../../sdk/renderer", "optional = true"),
            ],
        );
        repository.package(
            "vmux_desktop",
            "product/app",
            &[],
            &[
                ("vmux_app", "../../vmux_app", "features = ['desktop']"),
                ("vmux_ecs", "../../../sdk/vmux_ecs", ""),
            ],
        );
        repository.package(
            "vmux_dx",
            "sdk",
            &[],
            &[("vmux_ecs", "../../sdk/vmux_ecs", "")],
        );
        for (consumer, feature) in [("core", "contracts"), ("host", "host")] {
            repository.write(&format!("tests/sdk/{consumer}/Cargo.toml"), &format!("[workspace]\n[package]\nname = 'sdk-{consumer}'\nversion = '1.0.0'\nedition = '2024'\n[dependencies]\nvmux_app = {{ path = '../../../crates/product/vmux_app', features = ['{feature}'] }}"));
            repository.write(&format!("tests/sdk/{consumer}/src/lib.rs"), "");
        }
        for manifest in [
            "Cargo.toml",
            "tests/sdk/core/Cargo.toml",
            "tests/sdk/host/Cargo.toml",
        ] {
            let status = Command::new("cargo")
                .args([
                    "generate-lockfile",
                    "--offline",
                    "--manifest-path",
                    manifest,
                ])
                .current_dir(&repository.root)
                .status()
                .unwrap();
            assert!(status.success());
        }
        repository
    }

    fn package(
        &self,
        name: &str,
        directory: &str,
        features: &[(&str, &[&str])],
        dependencies: &[(&str, &str, &str)],
    ) {
        let path = format!("crates/{directory}/{name}");
        let mut source =
            format!("[package]\nname = '{name}'\nversion = '1.0.0'\nedition = '2024'\n");
        if !features.is_empty() {
            source.push_str("[features]\n");
            for (feature, values) in features {
                source.push_str(&format!(
                    "{feature} = {}\n",
                    serde_json::to_string(values).unwrap()
                ));
            }
        }
        if !dependencies.is_empty() {
            source.push_str("[dependencies]\n");
            for (dependency, target, options) in dependencies {
                source.push_str(&format!(
                    "{dependency} = {{ path = '{target}', {options} }}\n"
                ));
            }
        }
        self.write(&format!("{path}/Cargo.toml"), &source);
        self.write(&format!("{path}/src/lib.rs"), "pub fn value() -> u32 { 1 }");
    }

    fn write(&self, path: &str, source: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(&self.root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn snapshot(&self) -> String {
        self.git(&["add", "."]);
        self.git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Fixture",
        ]);
        self.git(&["rev-parse", "HEAD"])
    }
}

#[test]
fn git_manifest_history_retains_removed_inputs_without_reviving_old_test_targets() {
    let repository = Scope::fixture();
    let root = repository.root.clone();
    repository.write("crates/product/feature/vmux_layout/Cargo.toml", "[package]\nname = 'vmux_layout'\nversion = '1.0.0'\nedition = '2024'\n[dependencies]\nportable = { path = '../../sdk/portable' }");
    repository.git(&["init"]);
    let base = repository.snapshot();
    repository.write(
        "crates/product/feature/vmux_layout/Cargo.toml",
        "[package]\nname = 'renamed-layout'\nversion = '1.0.0'\nedition = '2024'",
    );
    repository.snapshot();
    let comparison = Comparison::parse(&["--base".into(), base.into()]).unwrap();
    let (base, files) = comparison.files(&root).unwrap().unwrap();
    assert_eq!(
        files,
        vec![PathBuf::from(
            "crates/product/feature/vmux_layout/Cargo.toml"
        )]
    );
    let mut workspace = Workspace::load(&root).unwrap();
    workspace.previous(&root, &base, &files).unwrap();
    let selection = workspace.select(&files).unwrap();
    assert_eq!(
        selection.packages,
        BTreeSet::from(["renamed-layout".into()])
    );
    assert_eq!(
        workspace.dependencies(selection.packages),
        BTreeSet::from([
            "renamed-layout".into(),
            "vmux_layout".into(),
            "portable".into()
        ])
    );
    repository.git(&["rm", "-r", "crates/product/feature/vmux_layout"]);
    repository.snapshot();
    let (base, files) = comparison.files(&root).unwrap().unwrap();
    let mut workspace = Workspace::load(&root).unwrap();
    workspace.previous(&root, &base, &files).unwrap();
    let selection = workspace.select(&files).unwrap();
    assert!(!selection.workspace);
    assert!(selection.packages.is_empty());
    assert!(selection.lint.is_empty());
}

#[test]
fn special_suites_use_direct_roots_and_feature_graphs_only_for_reuse_inputs() {
    let repository = Scope::fixture();
    let root = repository.root.clone();
    let workspace = Workspace::load(&root).unwrap();
    for (file, expected) in [
        (
            "crates/sdk/unrelated/src/lib.rs",
            [false, false, false, false, false, false],
        ),
        (
            "crates/sdk/renderer/src/lib.rs",
            [false, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_mcp/src/lib.rs",
            [false, false, false, false, false, false],
        ),
        (
            "crates/product/vmux_app/src/lib.rs",
            [true, true, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_ecs/src/lib.rs",
            [true, false, false, true, false, false],
        ),
        (
            "crates/product/feature/vmux_extension/src/core.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_project/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/product/feature/vmux_layout/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_feature/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_flex/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_lsp/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_api/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_macro/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_profile/src/lib.rs",
            [true, false, false, false, false, false],
        ),
        (
            "crates/sdk/vmux_ecs/src/cli.rs",
            [false, false, false, false, false, false],
        ),
        (
            "crates/product/app/vmux_desktop/src/lib.rs",
            [false, false, true, false, false, false],
        ),
        (
            "crates/product/feature/vmux_session/src/lib.rs",
            [false, false, false, false, true, false],
        ),
    ] {
        let mut selection = workspace.select(&[file.into()]).unwrap();
        workspace.variants(&root, &mut selection).unwrap();
        assert_eq!(
            [
                selection.sdk,
                selection.headless,
                selection.lean,
                selection.records,
                selection.render_free,
                selection.tooling
            ],
            expected,
            "{file}"
        );
        if file == "crates/product/vmux_app/src/lib.rs" {
            assert_eq!(
                selection.inputs["test-features"],
                BTreeSet::from([
                    "vmux_app".into(),
                    "vmux_mcp".into(),
                    "vmux_session".into(),
                    "vmux_ecs".into(),
                    "portable".into()
                ])
            );
        }
        if file == "crates/sdk/unrelated/src/lib.rs" {
            assert_eq!(
                selection.inputs["test-rust"],
                BTreeSet::from(["unrelated".into()])
            );
        }
    }
    let mut selection = workspace
        .select(&["tests/sdk/core/src/lib.rs".into()])
        .unwrap();
    workspace.variants(&root, &mut selection).unwrap();
    assert!(selection.sdk);
    assert!(!selection.headless);
    assert!(selection.packages.is_empty());
}

#[test]
fn pr_530_dx_cli_and_ecs_cli_changes_do_not_select_product_consumers_or_variants() {
    let mut workspace = Workspace::parse(
        Path::new("/repo"),
        concat!(
            "vmux_cli\0/repo/crates/product/app/vmux_cli/Cargo.toml\0vmux_dx,vmux_ecs\0",
            "vmux_dx\0/repo/crates/sdk/vmux_dx/Cargo.toml\0vmux_ecs\0",
            "vmux_ecs\0/repo/crates/sdk/vmux_ecs/Cargo.toml\0\0",
            "vmux_desktop\0/repo/crates/product/app/vmux_desktop/Cargo.toml\0vmux_cli,vmux_ecs\0",
            "vmux_app\0/repo/crates/product/vmux_app/Cargo.toml\0vmux_ecs\0",
            "unrelated\0/repo/crates/product/feature/unrelated/Cargo.toml\0vmux_ecs\0",
        ),
    )
    .unwrap();
    workspace.config = Workspace::fixture_config();
    let selection = workspace
        .select(&[
            "crates/product/app/vmux_cli/ecs-policy.ron".into(),
            "crates/product/app/vmux_cli/src/plugin.rs".into(),
            "crates/product/app/vmux_cli/tests/dx.rs".into(),
            "crates/sdk/vmux_dx/Cargo.toml".into(),
            "crates/sdk/vmux_dx/src/cargo.rs".into(),
            "crates/sdk/vmux_dx/src/debug.rs".into(),
            "crates/sdk/vmux_ecs/src/cli.rs".into(),
            "docs/dx/architecture.md".into(),
        ])
        .unwrap();
    assert_eq!(
        selection.lint,
        BTreeSet::from(["vmux_cli".into(), "vmux_dx".into(), "vmux_ecs".into()])
    );
    assert_eq!(
        selection.packages,
        BTreeSet::from(["vmux_cli".into(), "vmux_ecs".into()])
    );
    assert!(selection.tooling);
    assert!(!selection.workspace);
    assert!(!selection.sdk);
    assert!(!selection.headless);
    assert!(!selection.lean);
    assert!(!selection.records);
    assert!(!selection.render_free);
}

#[test]
fn explicit_global_inputs_require_full_validation() {
    for path in [
        "Cargo.lock",
        "tool-versions.env",
        "Cargo.toml",
        "vmux.toml",
        ".cargo/config.toml",
        "rust-toolchain.toml",
        ".github/workflows/ci.yml",
    ] {
        let selection = Workspace::fixture().select(&[path.into()]).unwrap();
        assert!(selection.workspace, "{path}");
        assert!(selection.lean, "{path}");
    }
    for path in [
        ".github/workflows/compiler-cache.yml",
        ".github/workflows/cache-maintenance.yml",
        ".github/workflows/deploy-website.yml",
        ".github/workflows/release.yml",
        ".github/workflows/windows-sdk.yml",
    ] {
        let selection = Workspace::fixture().select(&[path.into()]).unwrap();
        assert!(!selection.workspace, "{path}");
        assert!(selection.packages.is_empty(), "{path}");
        assert!(selection.lint.is_empty(), "{path}");
    }
}

#[test]
fn unknown_owners_report_the_path_without_expanding_pr_validation() {
    let workspace = Workspace::fixture();
    for path in [
        "crates/product/feature/removed/src/lib.rs",
        "patches/unknown/src/lib.rs",
        "other-policy.ron",
    ] {
        let error = workspace.select(&[path.into()]).err().unwrap().to_string();
        assert_eq!(error, format!("CI input has no package owner: {path}"));
    }
    let docs = workspace.select(&["docs/ux/terminal.md".into()]).unwrap();
    assert!(!docs.workspace);
    assert!(docs.packages.is_empty());
    assert!(docs.lint.is_empty());
    let mut with_dx = Workspace::parse(
        Path::new("/repo"),
        "vmux_dx\0/repo/crates/sdk/vmux_dx/Cargo.toml\0\0",
    )
    .unwrap();
    with_dx.config = Workspace::fixture_config();
    let js_sdk = with_dx
        .select(&["packages/vmux-js/src/index.js".into()])
        .unwrap();
    assert!(!js_sdk.workspace);
    assert!(js_sdk.packages.is_empty());
}

#[test]
fn desktop_test_targets_are_partitioned_from_other_changed_packages() {
    let workspace = Workspace::fixture();
    for (files, expected) in [
        (vec!["crates/product/app/vmux_desktop/src/lib.rs"], ""),
        (vec!["crates/product/feature/leaf/src/lib.rs"], "-p leaf"),
        (
            vec![
                "crates/product/app/vmux_desktop/src/lib.rs",
                "crates/product/feature/leaf/src/lib.rs",
            ],
            "-p leaf",
        ),
    ] {
        let mut paths = Vec::new();
        for file in files {
            paths.push(PathBuf::from(file));
        }
        let selection = workspace.select(&paths).unwrap();
        assert_eq!(ScopeArguments::from(&selection).0, expected);
    }
}

#[test]
fn desktop_changes_keep_lean_feature_tests() {
    let selection = Workspace::fixture()
        .select(&["crates/product/app/vmux_desktop/src/lib.rs".into()])
        .unwrap();
    assert_eq!(selection.packages, BTreeSet::from(["vmux_desktop".into()]));
    assert!(selection.lean);
}

#[test]
fn vendored_consumers_are_tested_without_formatting_or_linting_them() {
    let workspace = Workspace::parse(
        Path::new("/repo"),
        concat!(
            "owned\0/repo/crates/product/feature/owned/Cargo.toml\0\0",
            "vendor\0/repo/patches/vendor/Cargo.toml\0owned\0",
        ),
    )
    .unwrap();
    let selection = workspace
        .select(&["crates/product/feature/owned/src/lib.rs".into()])
        .unwrap();
    assert_eq!(selection.packages, BTreeSet::from(["owned".into()]));
    assert_eq!(selection.lint, BTreeSet::from(["owned".into()]));
    assert_eq!(workspace.full().lint, BTreeSet::from(["owned".into()]));
}

#[test]
fn macos_ecs_lint_runs_only_for_macos_relevant_changes() {
    let repository = Scope::fixture();
    let root = repository.root.clone();
    repository.git(&["init"]);
    let base = repository.snapshot();

    repository.write(
        "crates/sdk/unrelated/src/lib.rs",
        "pub fn value() -> u32 { 2 }\n",
    );
    repository.snapshot();
    let comparison = Comparison::parse(&["--base".into(), base.clone().into()]).unwrap();
    let (merge_base, files) = comparison.files(&root).unwrap().unwrap();
    let workspace = Workspace::load(&root).unwrap();
    let mut selection = workspace.select(&files).unwrap();
    workspace
        .macos_lint(&root, &merge_base, &files, &mut selection)
        .unwrap();
    assert!(!selection.macos_lint);

    repository.write(
        "crates/sdk/unrelated/src/macos.rs",
        "pub fn helper() -> u32 { 1 }\n",
    );
    let before_cfg = repository.snapshot();
    let (merge_base, files) = comparison.files(&root).unwrap().unwrap();
    let mut selection = workspace.select(&files).unwrap();
    workspace
        .macos_lint(&root, &merge_base, &files, &mut selection)
        .unwrap();
    assert!(selection.macos_lint);

    repository.write(
        "crates/sdk/portable/src/lib.rs",
        "#[cfg(target_os = \"macos\")]\npub fn mac() -> u32 { 1 }\npub fn value() -> u32 { 1 }\n",
    );
    let with_cfg = repository.snapshot();
    let added = Comparison::parse(&["--base".into(), before_cfg.into()]).unwrap();
    let (merge_base, files) = added.files(&root).unwrap().unwrap();
    let mut selection = workspace.select(&files).unwrap();
    workspace
        .macos_lint(&root, &merge_base, &files, &mut selection)
        .unwrap();
    assert!(selection.macos_lint);

    repository.write(
        "crates/sdk/portable/src/lib.rs",
        "pub fn value() -> u32 { 1 }\n",
    );
    repository.snapshot();
    let removed = Comparison::parse(&["--base".into(), with_cfg.into()]).unwrap();
    let (merge_base, files) = removed.files(&root).unwrap().unwrap();
    let mut selection = workspace.select(&files).unwrap();
    workspace
        .macos_lint(&root, &merge_base, &files, &mut selection)
        .unwrap();
    assert!(selection.macos_lint);

    assert!(
        workspace
            .select(&["crates/product/app/vmux_desktop/src/lib.rs".into()])
            .unwrap()
            .macos_lint
    );
    assert!(
        !workspace
            .select(&["crates/sdk/vmux_dx/src/lib.rs".into()])
            .unwrap()
            .macos_lint
    );
    assert!(workspace.full().macos_lint);
}
