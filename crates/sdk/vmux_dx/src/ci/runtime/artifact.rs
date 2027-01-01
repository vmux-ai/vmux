use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::io::fs::CapturedSources;
use super::{Context, EnvText, Stage};
use crate::Settings;
use crate::environment::EnvVar;

mod digest;
mod store;
mod transfer;

pub(super) struct CiArtifactPlugin;

impl bevy_app::Plugin for CiArtifactPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            transfer::TransferPlugin,
            digest::DigestPlugin,
            store::StorePlugin,
        ))
        .configure_sets(
            Update,
            (
                ArtifactStep::Transfer,
                ArtifactStep::Digest,
                ArtifactStep::Store,
            )
                .chain()
                .in_set(Stage::Step),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ArtifactStep {
    Transfer,
    Digest,
    Store,
}

#[derive(Component)]
pub(super) struct TreeSlot;

#[derive(Component)]
pub(super) struct ToolchainSlot;

#[derive(Component)]
pub(super) struct BinarySlot;

#[derive(Component)]
pub(super) struct ManifestSlot;

#[derive(Component)]
pub(super) struct BinaryWriteSlot;

#[derive(Component)]
pub(super) struct ManifestWriteSlot;

#[derive(Component)]
pub(super) struct PrintSlot;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) version: u8,
    pub(super) repository: String,
    pub(super) run: String,
    pub(super) tree: String,
    pub(super) toolchain: String,
    pub(super) os: String,
    pub(super) arch: String,
    pub(super) features: String,
    pub(super) compile: String,
    pub(super) build_identity: String,
}
impl TryFrom<(&Settings, &str, &[u8])> for Identity {
    type Error = String;

    fn try_from((settings, tree, toolchain): (&Settings, &str, &[u8])) -> Result<Self, String> {
        let repository = EnvText::try_from((&settings.0, "GITHUB_REPOSITORY"))?.0;
        let run = EnvText::try_from((&settings.0, "GITHUB_RUN_ID"))?.0;
        let os = EnvText::try_from((&settings.0, "RUNNER_OS"))?.0;
        let arch = EnvText::try_from((&settings.0, "RUNNER_ARCH"))?.0;
        if repository.split('/').count() != 2
            || repository.split('/').any(str::is_empty)
            || !run.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err("Invalid CI artifact provenance".into());
        }
        if !matches!(os.as_str(), "Linux" | "macOS") || !matches!(arch.as_str(), "X64" | "ARM64") {
            return Err("Unsupported CI artifact platform".into());
        }
        let tree = tree.trim().to_owned();
        if tree.len() != 40 || !tree.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid artifact tree".into());
        }
        let source = str::from_utf8(toolchain).map_err(|error| error.to_string())?;
        let manifest: toml::Value = toml::from_str(source).map_err(|error| error.to_string())?;
        let channel = manifest
            .get("toolchain")
            .and_then(|value| value.get("channel"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing pinned Rust toolchain")?
            .to_owned();
        if channel.is_empty() {
            return Err("Missing pinned Rust toolchain".into());
        }
        Ok(Self {
            version: 2,
            repository,
            run,
            tree,
            toolchain: channel,
            os,
            arch,
            features: "dx,ci-syntax".into(),
            compile: if EnvVar::from((&settings.0, "VMUX_CI_FAST_RUST")).0 == Some(OsStr::new("1"))
            {
                "opt1-cgu16".into()
            } else {
                "default".into()
            },
            build_identity: if EnvVar::from((&settings.0, "VMUX_CI_VALIDATION")).0
                == Some(OsStr::new("1"))
            {
                "validation".into()
            } else {
                "product".into()
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Manifest {
    #[serde(flatten)]
    pub(super) identity: Identity,
    pub(super) sha256: String,
}

impl TryFrom<(Identity, &[u8])> for Manifest {
    type Error = String;

    fn try_from((identity, bytes): (Identity, &[u8])) -> Result<Self, String> {
        if bytes.is_empty() || bytes.len() > 256 * 1024 * 1024 {
            return Err("Invalid development CLI bytes".into());
        }
        Ok(Self {
            identity,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(super) struct CacheIdentity {
    pub(super) version: u8,
    pub(super) repository: String,
    pub(super) toolchain: String,
    pub(super) os: String,
    pub(super) arch: String,
    pub(super) features: String,
    pub(super) compile: String,
    pub(super) build_identity: String,
    pub(super) input: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct CachedManifest {
    #[serde(flatten)]
    pub(super) identity: CacheIdentity,
    pub(super) sha256: String,
}

impl TryFrom<(CacheIdentity, &[u8])> for CachedManifest {
    type Error = String;

    fn try_from((identity, bytes): (CacheIdentity, &[u8])) -> Result<Self, String> {
        if bytes.is_empty() || bytes.len() > 256 * 1024 * 1024 {
            return Err("Invalid development CLI bytes".into());
        }
        Ok(Self {
            identity,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        })
    }
}
#[derive(Component, Default)]
#[require(digest::KeyPhase)]
pub(super) struct Key {
    pub(super) identity: Option<CacheIdentity>,
}

struct DependencyDirectories {
    directories: BTreeSet<String>,
    lints_prefix: Option<String>,
}

impl TryFrom<(&Context, &str)> for DependencyDirectories {
    type Error = String;

    fn try_from((context, graph): (&Context, &str)) -> Result<Self, Self::Error> {
        let mut directories = BTreeSet::new();
        for line in graph.lines() {
            let line = line.strip_suffix(" (*)").unwrap_or(line);
            let Some((_, path)) = line.rsplit_once(" (") else {
                continue;
            };
            let Some(path) = path.strip_suffix(')') else {
                continue;
            };
            if !path.starts_with('/') {
                continue;
            }
            let path = PathBuf::from(path)
                .canonicalize()
                .map_err(|error| error.to_string())?;
            let relative = path
                .strip_prefix(&context.root)
                .map_err(|_| "CLI dependency escapes its checkout")?;
            if relative.as_os_str().is_empty() {
                return Err("CLI dependency escapes its checkout".into());
            }
            directories.insert(format!(
                "{}/",
                relative.to_str().ok_or("CLI path must be UTF-8")?
            ));
        }
        let config = crate::project_config::DxProjectConfig::try_from(&context.root).ok();
        let expected_cli = config
            .as_ref()
            .and_then(|cfg| cfg.workspace.cli_dir.as_deref())
            .map(|dir| format!("{}/", dir.trim_end_matches('/')));
        if let Some(expected_cli) = expected_cli
            && !directories.contains(&expected_cli)
        {
            return Err("CLI dependency graph lacks its root".into());
        } else if directories.is_empty() {
            return Err("CLI dependency graph lacks its root".into());
        }
        let lints_prefix = config
            .and_then(|cfg| cfg.lint.dylint_path)
            .map(|dir| format!("{}/", dir.trim_end_matches('/')));
        Ok(Self {
            directories,
            lints_prefix,
        })
    }
}

pub(super) struct KeyPaths<'a>(pub(super) &'a Context, pub(super) Vec<PathBuf>);

impl<'a> TryFrom<(&str, &str, &'a Context)> for KeyPaths<'a> {
    type Error = String;

    fn try_from((listed, graph, context): (&str, &str, &'a Context)) -> Result<Self, Self::Error> {
        let deps = DependencyDirectories::try_from((context, graph))?;
        let mut paths = Vec::new();
        for name in listed.split('\0') {
            if name.is_empty()
                || deps
                    .lints_prefix
                    .as_deref()
                    .is_some_and(|prefix| name.starts_with(prefix))
            {
                continue;
            }
            if matches!(
                name,
                "Cargo.toml"
                    | "Cargo.lock"
                    | "vmux.toml"
                    | "rust-toolchain.toml"
                    | "tool-versions.env"
                    | ".github/actions/setup-rust/action.yml"
            ) || name.starts_with(".cargo/")
                || name.starts_with("crates/build") && name.ends_with(".rs")
                || deps
                    .directories
                    .iter()
                    .any(|directory| name.starts_with(directory))
            {
                paths.push(PathBuf::from(name));
            }
        }
        Ok(Self(context, paths))
    }
}

impl
    TryFrom<(
        Identity,
        &Settings,
        &CapturedSources,
        &str,
        &str,
        &str,
        &Context,
    )> for CacheIdentity
{
    type Error = String;

    fn try_from(
        (current, settings, facts, compiler, cargo, graph, context): (
            Identity,
            &Settings,
            &CapturedSources,
            &str,
            &str,
            &str,
            &Context,
        ),
    ) -> Result<Self, Self::Error> {
        let deps = DependencyDirectories::try_from((context, graph))?;
        let mut identity = Self {
            version: 2,
            repository: current.repository,
            toolchain: current.toolchain,
            os: current.os,
            arch: current.arch,
            features: current.features,
            compile: current.compile,
            build_identity: current.build_identity,
            input: String::new(),
        };
        let mut hash = Sha256::new();
        hash.update(serde_json::to_vec(&identity).map_err(|error| error.to_string())?);
        hash.update(compiler);
        hash.update(cargo);
        hash.update(graph.replace(
            context.root.to_str().ok_or("CI checkout must be UTF-8")?,
            "<checkout>",
        ));
        hash.update(&digest::SettingsHashInput::from(settings).0);
        let mut required = BTreeSet::from([
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "tool-versions.env",
        ]);
        if !facts.links.is_empty() {
            return Err("CLI compile inputs contain links".into());
        }
        for file in &facts.files {
            if deps
                .lints_prefix
                .as_deref()
                .is_some_and(|prefix| file.name.starts_with(prefix))
            {
                continue;
            }
            let shared = required.contains(file.name.as_str())
                || file.name == "vmux.toml"
                || file.name.starts_with(".cargo/")
                || file.name.starts_with("crates/build") && file.name.ends_with(".rs")
                || file.name == ".github/actions/setup-rust/action.yml";
            if !shared
                && !deps
                    .directories
                    .iter()
                    .any(|directory| file.name.starts_with(directory))
            {
                continue;
            }
            hash.update(format!("{}\0{}\0{}\0", file.name, file.mode, file.hash));
            required.remove(file.name.as_str());
        }
        if !required.is_empty() {
            return Err("CLI compile inputs are missing".into());
        }
        identity.input = format!("{:x}", hash.finalize());
        Ok(identity)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::fs::symlink;

    use crate::ci::runtime::tests::Fixture;
    use crate::environment::EnvVar;

    #[test]
    fn cli_identity_waits_for_compiler_toolchain_installation_before_cargo_probes() {
        let mut fixture = Fixture::new();
        fixture.cli();
        let compiler = fixture.execute("rustc", &["-vV"]).stdout;
        fixture.write("compiler-version", compiler);
        let root = fixture.root().to_path_buf();
        fixture
            .environment
            .values
            .insert(("VMUX_TEST_ROOT").into(), (root.as_os_str()).into());
        for (name, variable) in [("rustc", "VMUX_TEST_RUSTC"), ("cargo", "VMUX_TEST_CARGO")] {
            let output = fixture.execute("rustup", &["which", name]);
            let path = String::from_utf8(output.stdout).unwrap();
            fixture
                .environment
                .values
                .insert((variable).into(), (path.trim()).into());
        }
        fixture.mock_tool("rustc", "#!/bin/sh\nif [ \"$1\" = '-vV' ]; then\n  sleep 0.2\n  touch \"$VMUX_TEST_ROOT/compiler-ready\"\n  cat \"$VMUX_TEST_ROOT/compiler-version\"\nelse\n  exec \"$VMUX_TEST_RUSTC\" \"$@\"\nfi\n");
        fixture.mock_tool("cargo", "#!/bin/sh\nif [ ! -f \"$VMUX_TEST_ROOT/compiler-ready\" ]; then\n  echo 'Cargo started before compiler toolchain installation completed' >&2\n  exit 1\nfi\nexec \"$VMUX_TEST_CARGO\" \"$@\"\n");
        fixture.mock_tool("compiler-wrapper", "#!/bin/sh\ncd /\nexec \"$@\"\n");
        fixture.environment.values.insert(
            ("RUSTC_WRAPPER").into(),
            (fixture.root().join("bin/compiler-wrapper").as_os_str()).into(),
        );
        fixture
            .run("cli-key", &[])
            .expect("Cargo probes must wait for compiler completion");
    }
    #[test]
    fn artifact_provenance_and_checksum_refusals_preserve_the_installed_binary() {
        let mut fixture = Fixture::new();
        fixture.write("binary", "new binary");
        fixture
            .run("artifact-publish", &["binary", "artifact"])
            .unwrap();
        fixture.run("artifact-install", &["artifact"]).unwrap();
        assert_eq!(
            fs::read(fixture.root().join(".vmux/bin/vmux")).unwrap(),
            b"new binary"
        );
        for (key, value) in [
            ("GITHUB_RUN_ID", "1000"),
            ("RUNNER_OS", "macOS"),
            ("RUNNER_ARCH", "ARM64"),
            ("VMUX_CI_FAST_RUST", "0"),
            ("VMUX_CI_VALIDATION", "0"),
        ] {
            let original = EnvVar::from((&fixture.environment, key))
                .0
                .unwrap()
                .to_owned();
            fixture
                .environment
                .values
                .insert((key).into(), (value).into());
            assert!(
                fixture
                    .run("artifact-install", &["artifact"])
                    .unwrap_err()
                    .contains("provenance")
            );
            fixture
                .environment
                .values
                .insert((key).into(), (original).into());
        }
        fixture.write("artifact/vmux", "tampered");
        assert!(
            fixture
                .run("artifact-install", &["artifact"])
                .unwrap_err()
                .contains("checksum")
        );
        assert_eq!(
            fs::read(fixture.root().join(".vmux/bin/vmux")).unwrap(),
            b"new binary"
        );
    }
    #[test]
    fn corrupt_cache_symlinks_rebuild_without_touching_their_targets() {
        for directory_link in [false, true] {
            let fixture = Fixture::new();
            fixture.cli();
            fixture.run("cli-key", &[]).unwrap();
            fixture.write(".vmux/bin/vmux", "fresh binary");
            let external = tempfile::tempdir().unwrap();
            let target = external.path().join("target");
            fs::write(&target, "external").unwrap();
            if directory_link {
                symlink(external.path(), fixture.root().join(".vmux/cli-cache")).unwrap();
            } else {
                fs::create_dir(fixture.root().join(".vmux/cli-cache")).unwrap();
                for name in ["vmux", "manifest.json"] {
                    symlink(&target, fixture.root().join(".vmux/cli-cache").join(name)).unwrap();
                }
            }
            assert_eq!(
                Fixture::outputs(&fixture.run("cli-reuse", &[".vmux/cli-cache"]).unwrap())["reused"],
                "false"
            );
            fixture.run("cli-publish", &[".vmux/cli-cache"]).unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"external");
            assert_eq!(
                Fixture::outputs(&fixture.run("cli-reuse", &[".vmux/cli-cache"]).unwrap())["reused"],
                "true"
            );
        }
    }
    #[test]
    fn cli_cache_inputs_follow_actual_dependencies_and_embedded_settings() {
        let mut fixture = Fixture::new();
        fixture.cli();
        let first = Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"].clone();
        fixture.write("unrelated/app.rs", "unrelated");
        fixture.commit();
        let second = Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"].clone();
        assert_eq!(first, second);
        symlink("missing", fixture.root().join("unrelated/link")).unwrap();
        fixture.commit();
        assert_eq!(
            first,
            Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"]
        );
        fixture
            .environment
            .values
            .insert(("VMUX_UPDATE_PUBLIC_KEY").into(), ("new key").into());
        assert_ne!(
            first,
            Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"]
        );
        fixture
            .environment
            .values
            .remove(OsStr::new("VMUX_UPDATE_PUBLIC_KEY"));
        fixture.write(
            "crates/product/app/vmux_cli/src/main.rs",
            "fn main() { println!(\"changed\"); }",
        );
        fixture.commit();
        assert_ne!(
            first,
            Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"]
        );
    }

    #[test]
    fn cli_cache_key_ignores_separate_dylint_workspace_under_vmux_dx() {
        let fixture = Fixture::new();
        fixture.write(
            "vmux.toml",
            "[project]\nname = \"fixture\"\nkind = \"workspace\"\n[workspace]\ncli_dir = \"crates/product/app/vmux_cli\"\n[lint]\ndylint_path = \"crates/sdk/vmux_dx/lints\"\n",
        );
        fixture.write(
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/product/app/vmux_cli\", \"crates/sdk/vmux_dx\"]\n[workspace.package]\nversion = \"1.0.0\"\n",
        );
        fixture.write(
            "crates/sdk/vmux_dx/Cargo.toml",
            "[package]\nname = \"vmux_dx\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
        );
        fixture.write(
            "crates/sdk/vmux_dx/src/lib.rs",
            "pub fn marker() -> u8 { 1 }\n",
        );
        fixture.write(
            "crates/product/app/vmux_cli/Cargo.toml",
            "[package]\nname = \"vmux_cli\"\nversion = \"1.0.0\"\nedition = \"2021\"\n[features]\ndx = [\"dep:vmux_dx\"]\nci-syntax = []\n[dependencies]\nvmux_dx = { path = \"../../../sdk/vmux_dx\", optional = true }\n",
        );
        fixture.write(
            "crates/product/app/vmux_cli/src/main.rs",
            "fn main() { let _ = crate::marker(); }\n",
        );
        fixture.execute("cargo", &["generate-lockfile", "--offline"]);
        fixture.commit();
        let initial = Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"].clone();
        fixture.write("crates/sdk/vmux_dx/lints/src/lib.rs", "pub fn lint() {}\n");
        fixture.commit();
        assert_eq!(
            initial,
            Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"]
        );
        fixture.write(
            "crates/sdk/vmux_dx/src/lib.rs",
            "pub fn marker() -> u8 { 2 }\n",
        );
        fixture.commit();
        assert_ne!(
            initial,
            Fixture::outputs(&fixture.run("cli-key", &[]).unwrap())["key"]
        );
    }
}
