use std::process::Command;

use super::Workspace;

#[test]
fn publishable_sdk_crates_satisfy_metadata_topology_and_license_policies() {
    let root = Workspace::current().0;
    let audit = vmux_dx::publish_audit::PublishAudit::new(&root).expect("workspace publish audit");
    audit
        .verify_manifests()
        .expect("publishable SDK crate manifests must satisfy metadata and DAG policies");

    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(&root)
        .output()
        .expect("cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata = String::from_utf8(output.stdout).expect("UTF-8 cargo metadata");
    vmux_dx::publish_audit::LicenseAudit::default()
        .verify_metadata(&metadata, audit.catalog())
        .expect("publishable SDK dependency closure must satisfy third-party license policy");

    assert!(
        root.join("crates/sdk/LICENSE-MIT").is_file()
            && root.join("crates/sdk/LICENSE-APACHE").is_file(),
        "crates/sdk/ must include LICENSE-MIT and LICENSE-APACHE"
    );
    assert!(
        root.join("crates/product/LICENSE").is_file(),
        "crates/product/ must include LICENSE (GPL-3.0-or-later)"
    );
    for spec in audit.catalog() {
        if spec.in_sdk_closure {
            assert!(
                spec.dir.starts_with("crates/sdk/"),
                "SDK crate {} must live under crates/sdk/, found {}",
                spec.name,
                spec.dir
            );
        } else {
            assert!(
                spec.dir.starts_with("crates/product/") || spec.dir.starts_with("patches/"),
                "Product crate {} must live under crates/product/ or patches/, found {}",
                spec.name,
                spec.dir
            );
        }
    }
}

#[test]
fn publish_workflow_crate_lists_match_publish_catalog() {
    let root = Workspace::current().0;
    let workflow = std::fs::read_to_string(root.join(".github/workflows/publish-sdk.yml"))
        .expect("read .github/workflows/publish-sdk.yml");
    let audit = vmux_dx::publish_audit::PublishAudit::new(&root).expect("workspace publish audit");

    let expected_sdk = audit
        .catalog()
        .iter()
        .filter(|spec| spec.in_sdk_closure)
        .map(|spec| spec.name.as_str())
        .collect::<Vec<_>>();
    let expected_all = audit
        .catalog()
        .iter()
        .map(|spec| spec.name.as_str())
        .collect::<Vec<_>>();

    let actual_sdk = parse_bash_array(&workflow, "SDK_CRATES");
    let actual_all = parse_bash_array(&workflow, "ALL_CRATES");

    assert_eq!(
        actual_sdk, expected_sdk,
        ".github/workflows/publish-sdk.yml SDK_CRATES must match vmux.toml [[publish.crates]] (in_sdk_closure)"
    );
    assert_eq!(
        actual_all, expected_all,
        ".github/workflows/publish-sdk.yml ALL_CRATES must match vmux.toml [[publish.crates]]"
    );
}

fn parse_bash_array(source: &str, name: &str) -> Vec<String> {
    let header = format!("{name}=(");
    let start = source
        .find(&header)
        .unwrap_or_else(|| panic!("missing {header} in publish-sdk.yml"))
        + header.len();
    let rest = &source[start..];
    let end = rest
        .find(')')
        .unwrap_or_else(|| panic!("unterminated {header} in publish-sdk.yml"));
    rest[..end]
        .split_whitespace()
        .map(ToString::to_string)
        .collect()
}
