use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Context, EnvText, Stage};
use crate::Settings;
use crate::ci::runtime::io::fs::{CapturedSources, Location};

mod hydrate;
mod plan;
mod publish;

pub(super) struct CiSourcesPlugin;

impl bevy_app::Plugin for CiSourcesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            plan::PlanPlugin,
            hydrate::HydratePlugin,
            publish::PublishPlugin,
        ))
        .configure_sets(
            Update,
            (
                SourceStep::Inputs,
                SourceStep::Restore,
                SourceStep::Checkpoint,
            )
                .chain()
                .in_set(Stage::Step),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SourceStep {
    Inputs,
    Restore,
    Checkpoint,
}

#[derive(Component)]
pub(super) struct ListedSlot;

#[derive(Component)]
pub(super) struct FactsSlot;

#[derive(Component)]
pub(super) struct PrintSlot;

#[derive(Clone, Copy)]
pub(super) struct SourceTimestamp(pub(super) i128);

impl From<SystemTime> for SourceTimestamp {
    fn from(time: SystemTime) -> Self {
        Self(
            time.duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as i128,
        )
    }
}

impl From<&CapturedSources> for SourceTimestamp {
    fn from(facts: &CapturedSources) -> Self {
        let mut compiled = 0;
        for entry in &facts.entries {
            if !entry.directory
                && entry
                    .name
                    .file_name()
                    .is_some_and(|name| name == "invoked.timestamp")
            {
                compiled = compiled.max(entry.modified);
            }
        }
        Self(compiled)
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Configuration {
    pub(super) artifacts: Vec<String>,
    prefix: String,
    restore_prefix: String,
    key: String,
    pub(super) paths: String,
    pub(super) snapshot: String,
    pub(super) target: String,
    pub(super) receipt: String,
    workspace: String,
    pub(super) save: bool,
}
impl From<(&Settings, &str, &str)> for Configuration {
    fn from((settings, workspace, snapshot): (&Settings, &str, &str)) -> Self {
        let target = settings
            .0
            .get("INPUT_TARGET")
            .and_then(OsStr::to_str)
            .unwrap_or("target")
            .to_owned();
        let receipt = settings
            .0
            .get("INPUT_RECEIPT")
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{snapshot}.restore"));
        Self {
            artifacts: Vec::new(),
            prefix: String::new(),
            restore_prefix: String::new(),
            key: String::new(),
            paths: String::new(),
            snapshot: snapshot.into(),
            target,
            receipt,
            workspace: workspace.into(),
            save: settings.0.get("INPUT_SAVE") == Some(OsStr::new("true")),
        }
    }
}

impl fmt::Display for Configuration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "prefix={}\nrestore-prefix={}\nkey={}\npaths<<VMUX_CACHE_PATHS\n{}\nVMUX_CACHE_PATHS\nsnapshot={}\ntarget={}\nreceipt={}\nworkspace={}\nsave={}\n",
            self.prefix,
            self.restore_prefix,
            self.key,
            self.paths,
            self.snapshot,
            self.target,
            self.receipt,
            self.workspace,
            self.save
        )
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct FileStamp {
    pub(super) hash: String,
    pub(super) mode: u32,
    pub(super) mtime: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub(super) struct DirectoryStamp {
    pub(super) hash: Option<String>,
    pub(super) mtime: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Snapshot {
    pub(super) version: u8,
    pub(super) files: BTreeMap<String, FileStamp>,
    #[serde(default)]
    pub(super) directories: BTreeMap<String, DirectoryStamp>,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            version: 2,
            files: BTreeMap::new(),
            directories: BTreeMap::new(),
        }
    }
}

impl From<Option<&Vec<u8>>> for Snapshot {
    fn from(bytes: Option<&Vec<u8>>) -> Self {
        let Some(bytes) = bytes else {
            return Self::default();
        };
        match serde_json::from_slice::<Self>(bytes) {
            Ok(value) if value.version == 2 => value,
            _ => Self::default(),
        }
    }
}

impl From<&CapturedSources> for Snapshot {
    fn from(facts: &CapturedSources) -> Self {
        let mut snapshot = Self::default();
        let mut directory_hashes: BTreeMap<String, Sha256> = BTreeMap::new();
        for file in &facts.files {
            snapshot.files.insert(
                file.name.clone(),
                FileStamp {
                    hash: file.hash.clone(),
                    mode: file.mode,
                    mtime: file.modified.to_string(),
                },
            );
            let mut parent = Path::new(&file.name).parent();
            while let Some(path) = parent {
                let Some(name) = path.to_str().filter(|name| !name.is_empty()) else {
                    break;
                };
                directory_hashes
                    .entry(name.to_owned())
                    .or_default()
                    .update(format!("{}\0{}\0{}\0", file.name, file.hash, file.mode));
                parent = path.parent();
            }
        }
        for (name, directory) in &facts.directories {
            let complete = directory.children.iter().all(|child| {
                child.file && snapshot.files.contains_key(&child.name)
                    || child.directory && directory_hashes.contains_key(&child.name)
            });
            let hash = if complete {
                directory_hashes
                    .get(name)
                    .map(|hash| format!("{:x}", hash.clone().finalize()))
            } else {
                None
            };
            snapshot.directories.insert(
                name.clone(),
                DirectoryStamp {
                    hash,
                    mtime: directory.modified.to_string(),
                },
            );
        }
        snapshot
    }
}

pub(super) struct PublishedSnapshot;

impl From<(&mut Snapshot, &Snapshot, &CapturedSources)> for PublishedSnapshot {
    fn from((snapshot, receipt, facts): (&mut Snapshot, &Snapshot, &CapturedSources)) -> Self {
        let changed = SourceTimestamp::from(SystemTime::now())
            .0
            .max(SourceTimestamp::from(facts).0 + 1_000_000_000)
            .to_string();
        for (name, file) in &mut snapshot.files {
            file.mtime = match receipt.files.get(name) {
                Some(previous) if previous.hash == file.hash && previous.mode == file.mode => {
                    previous.mtime.clone()
                }
                _ => changed.clone(),
            };
        }
        for (name, directory) in &mut snapshot.directories {
            directory.mtime = match receipt.directories.get(name) {
                Some(previous) if directory.hash.is_some() && previous.hash == directory.hash => {
                    previous.mtime.clone()
                }
                _ => changed.clone(),
            };
        }
        Self
    }
}

#[derive(Component)]
#[require(plan::InputPhase)]
pub(super) struct Inputs {
    pub(super) partition: String,
    pub(super) workspace: String,
    pub(super) target: PathBuf,
    pub(super) scope_root: PathBuf,
}
pub(super) struct InputsManifests<'a>(pub(super) &'a Value, pub(super) &'a Context);

impl TryFrom<InputsManifests<'_>> for Vec<PathBuf> {
    type Error = String;

    fn try_from(InputsManifests(metadata, context): InputsManifests<'_>) -> Result<Self, String> {
        let members = metadata["workspace_members"]
            .as_array()
            .ok_or("Missing Cargo workspace members")?;
        if members.is_empty() {
            return Err("No workspace packages to cache".into());
        }
        let packages = metadata["packages"]
            .as_array()
            .ok_or("Missing Cargo workspace packages")?;
        let mut paths = Vec::new();
        for package in packages {
            if !members.contains(&package["id"]) {
                continue;
            }
            let path = PathBuf::from(
                package["manifest_path"]
                    .as_str()
                    .ok_or("Missing Cargo manifest path")?,
            );
            let relative = path
                .strip_prefix(&context.root)
                .map_err(|_| "Cargo manifest escapes source cache workspace")?;
            PathBuf::try_from(&Location::from((&context.root, relative)))?;
            paths.push(relative.into());
        }
        let workspace = PathBuf::from(
            metadata["workspace_root"]
                .as_str()
                .ok_or("Missing Cargo workspace root")?,
        );
        let relative = workspace
            .strip_prefix(&context.root)
            .map_err(|_| "Cargo workspace escapes checkout")?;
        for name in [
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config",
            ".cargo/config.toml",
        ] {
            paths.push(relative.join(name));
        }
        Ok(paths)
    }
}

struct ProfileSet(BTreeSet<String>);

impl TryFrom<&[u8]> for ProfileSet {
    type Error = String;

    fn try_from(bytes: &[u8]) -> Result<Self, String> {
        let source = str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let manifest: toml::Value = toml::from_str(source).map_err(|error| error.to_string())?;
        let mut profiles = BTreeSet::from(["debug".into(), "release".into()]);
        if let Some(table) = manifest.get("profile").and_then(toml::Value::as_table) {
            for name in table.keys() {
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
                {
                    return Err("Invalid Cargo profile name".into());
                }
                profiles.insert(
                    match name.as_str() {
                        "dev" | "test" => "debug",
                        "bench" => "release",
                        name => name,
                    }
                    .into(),
                );
            }
        }
        Ok(Self(profiles))
    }
}

pub(super) struct InputsDigest {
    pub(super) prefix: String,
    pub(super) restore_prefix: String,
}

impl TryFrom<(&Inputs, &Settings, &CapturedSources, &str)> for InputsDigest {
    type Error = String;

    fn try_from(
        (inputs, settings, facts, compiler): (&Inputs, &Settings, &CapturedSources, &str),
    ) -> Result<Self, Self::Error> {
        let mut hash = Sha256::new();
        hash.update(compiler);
        hash.update(format!(
            "workspace={}\0target={}\0",
            inputs.workspace,
            inputs.target.display()
        ));
        for name in settings.0.names() {
            let Some(key) = name.to_str() else {
                continue;
            };
            let Some(value) = settings.0.get(key).and_then(OsStr::to_str) else {
                continue;
            };
            if key == "RUSTFLAGS"
                || key == "CARGO_ENCODED_RUSTFLAGS"
                || key.starts_with("CARGO_BUILD_")
                || key.starts_with("CARGO_TARGET_")
                || key.starts_with("CARGO_PROFILE_")
                || key.starts_with("RUSTC")
                || matches!(
                    key,
                    "VMUX_CI_VALIDATION"
                        | "VMUX_BUILD_PROFILE"
                        | "VMUX_HOST_NAME"
                        | "CC"
                        | "CXX"
                        | "CFLAGS"
                        | "CXXFLAGS"
                        | "AR"
                )
            {
                hash.update(format!("{key}={value}\0"));
            }
        }
        let mut compatibility = hash.clone();
        for file in &facts.files {
            if file.name.ends_with("Cargo.toml")
                || file.name.ends_with("Cargo.lock")
                || file.name.ends_with(".cargo/config")
                || file.name.ends_with(".cargo/config.toml")
                || matches!(
                    file.name.as_str(),
                    "rust-toolchain.toml" | "tool-versions.env"
                )
            {
                hash.update(format!("{}\0{}\0{}\0", file.name, file.mode, file.hash));
                if !file.name.ends_with("Cargo.toml") && !file.name.ends_with("Cargo.lock") {
                    compatibility.update(format!("{}\0{}\0{}\0", file.name, file.mode, file.hash));
                }
            }
        }
        let os = EnvText::try_from((&settings.0, "RUNNER_OS"))?.0;
        let arch = EnvText::try_from((&settings.0, "RUNNER_ARCH"))?.0;
        let restore_prefix = format!(
            "vmux-source-v4-{os}-{arch}-{}-{:x}",
            inputs.partition,
            compatibility.finalize()
        );
        Ok(Self {
            prefix: format!("{restore_prefix}-{:x}", hash.finalize()),
            restore_prefix,
        })
    }
}

impl TryFrom<(&Inputs, &Settings, InputsDigest, &Value, &[u8])> for Configuration {
    type Error = String;

    fn try_from(
        (inputs, settings, digest, metadata, manifest): (
            &Inputs,
            &Settings,
            InputsDigest,
            &Value,
            &[u8],
        ),
    ) -> Result<Self, Self::Error> {
        let sha = EnvText::try_from((&settings.0, "GITHUB_SHA"))?.0;
        if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid cache Git identity".into());
        }
        let profiles = ProfileSet::try_from(manifest)?.0;
        let paths = BTreeSet::try_from(plan::ArtifactPlan {
            target: &inputs.target,
            metadata,
            profiles: &profiles,
        })?;
        let snapshot = format!(".vmux/source-cache-{}.json", inputs.partition);
        let target = inputs
            .target
            .to_str()
            .ok_or("Cargo target must be UTF-8")?
            .into();
        Ok(Self {
            key: format!("{}-{sha}", digest.prefix),
            prefix: digest.prefix,
            restore_prefix: digest.restore_prefix,
            artifacts: plan::ArtifactOrder::from(&paths).0,
            paths: format!(".vmux/workspace-cache-{}", inputs.partition),
            receipt: format!(
                "{snapshot}.{}.restore",
                SourceTimestamp::from(SystemTime::now()).0
            ),
            snapshot,
            target,
            workspace: inputs.workspace.clone(),
            save: settings.0.get("VMUX_CACHE_SAVE") == Some(OsStr::new("true")),
        })
    }
}

impl TryFrom<(&Context, &str)> for Context {
    type Error = String;

    fn try_from((context, workspace): (&Context, &str)) -> Result<Self, String> {
        if workspace == "." {
            return Ok(context.clone());
        }
        let path = PathBuf::try_from(&Location::from((&context.root, workspace)))?;
        if !path.is_dir() {
            return Err("CI workspace must be a directory".into());
        }
        Ok(Context { root: path })
    }
}

pub(super) struct NullSeparatedPaths(pub(super) Vec<PathBuf>);

impl From<&str> for NullSeparatedPaths {
    fn from(raw: &str) -> Self {
        let mut paths = Vec::new();
        for name in raw.split('\0') {
            if !name.is_empty() {
                paths.push(PathBuf::from(name));
            }
        }
        Self(paths)
    }
}

#[cfg(test)]
mod tests {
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
            fixture.environment.set(key, value);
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
        fixture.environment.set("INPUT_TARGET", "other-target");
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
            fixture.environment.set(key, value);
        }
        fixture
            .environment
            .set("GITHUB_SHA", fixture.git(&["rev-parse", "HEAD"]));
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
        fixture.environment.set("VMUX_CACHE_PARTITION", "fixture");
        fixture.environment.set("VMUX_CACHE_TARGET", "target");
        fixture
            .environment
            .set("GITHUB_SHA", fixture.git(&["rev-parse", "HEAD"]));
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
        fixture.environment.set("VMUX_CACHE_PARTITION", "fixture");
        fixture.environment.set("VMUX_CACHE_TARGET", "target");
        fixture
            .environment
            .set("GITHUB_SHA", fixture.git(&["rev-parse", "HEAD"]));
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
            fixture.environment.set(key, value);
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
            fixture.environment.set(key, value);
        }
        fixture
            .environment
            .set("GITHUB_SHA", fixture.git(&["rev-parse", "HEAD"]));
        let first = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
        for (input, output) in [
            ("INPUT_SNAPSHOT", "snapshot"),
            ("INPUT_TARGET", "target"),
            ("INPUT_RECEIPT", "receipt"),
        ] {
            fixture.environment.set(input, &first[output]);
        }
        fixture.environment.set("INPUT_SAVE", "true");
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
            fixture.environment.set(input, &changed[output]);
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
}
