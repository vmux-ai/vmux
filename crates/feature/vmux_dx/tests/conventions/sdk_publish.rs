use std::process::Command;

use super::Workspace;

#[test]
fn publishable_sdk_crates_satisfy_metadata_topology_and_license_policies() {
    let root = Workspace::current().0;
    vmux_dx::publish_audit::PublishAudit::new(&root)
        .expect("workspace publish audit")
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
        .verify_metadata(&metadata)
        .expect("publishable SDK dependency closure must satisfy third-party license policy");
}
