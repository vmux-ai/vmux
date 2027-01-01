use std::fs::{self, File};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, UNIX_EPOCH};

use crate::ci::runtime::tests::Fixture;
#[test]
fn restored_sources_reuse_only_matching_bytes_and_modes_and_keep_receipts_on_failure() {
    let mut fixture = Fixture::new();
    fixture.write("src/input.rs", "initial");
    fixture.commit();
    for (key, value) in [
        ("INPUT_SNAPSHOT", ".vmux/snapshot.json"),
        ("INPUT_TARGET", "target"),
        ("INPUT_SAVE", "true"),
    ] {
        fixture
            .environment
            .values
            .insert((key).into(), (value).into());
    }
    fixture.run("cache-restore", &[]).unwrap();
    fixture.run("cache-checkpoint", &[]).unwrap();
    let saved = fs::metadata(fixture.root().join("src/input.rs"))
        .unwrap()
        .mtime_nsec();
    let old = UNIX_EPOCH + Duration::from_secs(1);
    File::options()
        .write(true)
        .open(fixture.root().join("src/input.rs"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    fixture.run("cache-restore", &[]).unwrap();
    assert_eq!(
        fs::metadata(fixture.root().join("src/input.rs"))
            .unwrap()
            .mtime_nsec(),
        saved
    );
    fixture.run("cache-checkpoint", &[]).unwrap();
    fixture.write("src/input.rs", "changed");
    File::options()
        .write(true)
        .open(fixture.root().join("src/input.rs"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    fixture.run("cache-restore", &[]).unwrap();
    assert!(
        fs::metadata(fixture.root().join("src/input.rs"))
            .unwrap()
            .mtime()
            > 1
    );
    fixture.write(".vmux/snapshot.json.restore", "corrupt");
    assert!(fixture.run("cache-checkpoint", &[]).is_err());
    assert!(fixture.root().join(".vmux/snapshot.json.restore").exists());
    fixture.run("cache-restore", &[]).unwrap();
    fixture
        .environment
        .values
        .insert(("INPUT_TARGET").into(), ("other-target").into());
    assert!(
        fixture
            .run("cache-checkpoint", &[])
            .unwrap_err()
            .contains("identity")
    );
}
#[test]
fn cache_partitions_include_generated_lockfiles_and_custom_profiles() {
    let mut fixture = Fixture::new();
    fixture.cli();
    for (key, value) in [
        ("VMUX_CACHE_PARTITION", "fixture"),
        ("VMUX_CACHE_TARGET", "target"),
    ] {
        fixture
            .environment
            .values
            .insert((key).into(), (value).into());
    }
    fixture.environment.values.insert(
        ("GITHUB_SHA").into(),
        (fixture.git(&["rev-parse", "HEAD"])).into(),
    );
    let first = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    let manifest = fs::read_to_string(fixture.root().join("Cargo.toml")).unwrap();
    fixture.write(
        "Cargo.toml",
        format!("{manifest}\n[profile.custom]\ninherits = \"dev\"\n"),
    );
    let output = fixture.run("cache-inputs", &[]).unwrap();
    assert_ne!(first["prefix"], Fixture::outputs(&output)["prefix"]);
    assert_eq!(
        first["restore-prefix"],
        Fixture::outputs(&output)["restore-prefix"]
    );
    assert_eq!(first["paths"], Fixture::outputs(&output)["paths"]);
    fixture.git(&["rm", "--cached", "Cargo.lock"]);
    let before = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    let lock = fs::read_to_string(fixture.root().join("Cargo.lock")).unwrap();
    fixture.write("Cargo.lock", format!("{lock}\n"));
    let after = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    assert_ne!(before["prefix"], after["prefix"]);
    assert_eq!(before["restore-prefix"], after["restore-prefix"]);
    assert_eq!(before["paths"], after["paths"]);
}

#[test]
fn adding_workspace_members_and_targets_keeps_the_cache_archive_version_stable() {
    let mut fixture = Fixture::new();
    fixture.cli();
    fixture
        .environment
        .values
        .insert(("VMUX_CACHE_PARTITION").into(), ("fixture").into());
    fixture
        .environment
        .values
        .insert(("VMUX_CACHE_TARGET").into(), ("target").into());
    fixture.environment.values.insert(
        ("GITHUB_SHA").into(),
        (fixture.git(&["rev-parse", "HEAD"])).into(),
    );
    let first = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    fixture.write(
        "crates/util/added/Cargo.toml",
        "[package]\nname = \"added\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
    );
    fixture.write(
        "crates/util/added/src/lib.rs",
        "pub fn value() -> u32 { 1 }\n",
    );
    let manifest = fs::read_to_string(fixture.root().join("Cargo.toml")).unwrap();
    fixture.write(
        "Cargo.toml",
        manifest.replace(
            "members = [\"crates/product/app/vmux_cli\"]",
            "members = [\"crates/product/app/vmux_cli\", \"crates/util/added\"]",
        ),
    );
    fixture.execute("cargo", &["generate-lockfile", "--offline"]);
    fixture.commit();
    let added = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    assert_ne!(first["key"], added["key"]);
    assert_eq!(first["restore-prefix"], added["restore-prefix"]);
    assert_eq!(first["paths"], added["paths"]);
    let manifest = fs::read_to_string(
        fixture
            .root()
            .join("crates/product/app/vmux_cli/Cargo.toml"),
    )
    .unwrap();
    fixture.write(
        "crates/product/app/vmux_cli/Cargo.toml",
        format!("{manifest}\n[[bin]]\nname = \"extra\"\npath = \"src/extra.rs\"\n"),
    );
    fixture.write("crates/product/app/vmux_cli/src/extra.rs", "fn main() {}\n");
    fixture.commit();
    let extra = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    assert_ne!(added["key"], extra["key"]);
    assert_eq!(added["restore-prefix"], extra["restore-prefix"]);
    assert_eq!(added["paths"], extra["paths"]);
}

#[test]
fn fallback_cache_partitions_refuse_different_compiler_settings() {
    let mut fixture = Fixture::new();
    fixture.cli();
    fixture
        .environment
        .values
        .insert(("VMUX_CACHE_PARTITION").into(), ("fixture").into());
    fixture
        .environment
        .values
        .insert(("VMUX_CACHE_TARGET").into(), ("target").into());
    fixture.environment.values.insert(
        ("GITHUB_SHA").into(),
        (fixture.git(&["rev-parse", "HEAD"])).into(),
    );
    let original = fixture.environment.clone();
    let first = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    for (key, value) in [
        ("RUSTFLAGS", "-C opt-level=0"),
        ("CARGO_ENCODED_RUSTFLAGS", "-C\u{1f}opt-level=0"),
        ("CARGO_PROFILE_DEV_LTO", "thin"),
        ("CARGO_BUILD_TARGET", "aarch64-apple-darwin"),
        ("RUNNER_OS", "macOS"),
        ("RUNNER_ARCH", "ARM64"),
        ("VMUX_CI_VALIDATION", "0"),
        ("VMUX_CACHE_PARTITION", "other"),
        ("VMUX_CACHE_TARGET", "other-target"),
    ] {
        fixture.environment = original.clone();
        fixture
            .environment
            .values
            .insert((key).into(), (value).into());
        let changed = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
        assert_ne!(first["restore-prefix"], changed["restore-prefix"], "{key}");
    }
    fixture.environment = original;
    fixture.write(
        ".cargo/config.toml",
        "[build]\nrustflags = [\"-C\", \"opt-level=0\"]\n",
    );
    fixture.commit();
    let changed = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    assert_ne!(first["restore-prefix"], changed["restore-prefix"]);
}

#[test]
fn fallback_restore_keeps_unchanged_dependencies_fresh_and_rebuilds_changed_sources() {
    let mut fixture = Fixture::new();
    fixture.cli();
    fixture.write(
        "crates/util/cache_dependency/Cargo.toml",
        "[package]\nname = \"cache_dependency\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
    );
    fixture.write(
        "crates/util/cache_dependency/src/lib.rs",
        "pub fn value() -> u32 { 7 }\n",
    );
    let manifest = fs::read_to_string(
        fixture
            .root()
            .join("crates/product/app/vmux_cli/Cargo.toml"),
    )
    .unwrap();
    fixture.write("crates/product/app/vmux_cli/Cargo.toml", format!("{manifest}\n[dependencies]\ncache_dependency = {{ path = \"../../../util/cache_dependency\" }}\n"));
    fixture.write(
        "crates/product/app/vmux_cli/src/main.rs",
        "fn main() { println!(\"{}\", cache_dependency::value()); }\n",
    );
    fixture.execute("cargo", &["generate-lockfile", "--offline"]);
    fixture.commit();
    for (key, value) in [
        ("VMUX_CACHE_PARTITION", "fixture"),
        ("VMUX_CACHE_TARGET", "target"),
        ("VMUX_CACHE_SAVE", "true"),
    ] {
        fixture
            .environment
            .values
            .insert((key).into(), (value).into());
    }
    fixture.environment.values.insert(
        ("GITHUB_SHA").into(),
        (fixture.git(&["rev-parse", "HEAD"])).into(),
    );
    let first = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    for (input, output) in [
        ("INPUT_SNAPSHOT", "snapshot"),
        ("INPUT_TARGET", "target"),
        ("INPUT_RECEIPT", "receipt"),
    ] {
        fixture
            .environment
            .values
            .insert((input).into(), (&first[output]).into());
    }
    fixture
        .environment
        .values
        .insert(("INPUT_SAVE").into(), ("true").into());
    fixture.run("cache-restore", &[]).unwrap();
    fixture.execute("cargo", &["build", "--offline", "--quiet"]);
    fixture.run("cache-checkpoint", &[]).unwrap();
    let mut dependency = None;
    for entry in fs::read_dir(fixture.root().join("target/debug/deps")).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("libcache_dependency-")
            && path
                .extension()
                .is_some_and(|extension| extension == "rlib")
        {
            dependency = Some(path);
            break;
        }
    }
    let dependency = dependency.unwrap();
    let compiled = fs::metadata(&dependency).unwrap().modified().unwrap();
    fixture.write("crates/product/app/vmux_cli/Cargo.toml", format!("{manifest}\n[dependencies]\ncache_dependency = {{ path = \"../../../util/cache_dependency\" }}\n[package.metadata.fixture]\nrevision = 2\n"));
    let lock = fs::read_to_string(fixture.root().join("Cargo.lock")).unwrap();
    fixture.write("Cargo.lock", format!("{lock}\n"));
    fixture.write(
        "crates/product/app/vmux_cli/src/main.rs",
        "fn main() { println!(\"{}\", cache_dependency::value() + 1); }\n",
    );
    let changed = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
    assert_ne!(first["key"], changed["key"]);
    assert_eq!(first["restore-prefix"], changed["restore-prefix"]);
    for (input, output) in [
        ("INPUT_SNAPSHOT", "snapshot"),
        ("INPUT_TARGET", "target"),
        ("INPUT_RECEIPT", "receipt"),
    ] {
        fixture
            .environment
            .values
            .insert((input).into(), (&changed[output]).into());
    }
    fixture.run("cache-restore", &[]).unwrap();
    fixture.execute("cargo", &["build", "--offline", "--quiet"]);
    assert_eq!(
        compiled,
        fs::metadata(dependency).unwrap().modified().unwrap()
    );
    let output = fixture.execute("target/debug/vmux_cli", &[]);
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "8");
    fixture.run("cache-checkpoint", &[]).unwrap();
}
