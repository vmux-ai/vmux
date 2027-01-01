use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::iter;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::Result;
use crate::consumer_graph::Graph;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;
use crate::fs_jobs::{CopyFile, CreateDir, ReadDir};
use crate::publish_audit::PublishRunner;
use crate::temporary::Temporary;

#[derive(Clone)]
pub struct Consumer {
    root: PathBuf,
    target: PathBuf,
    environment: Environment,
    args: Vec<OsString>,
}

impl TryFrom<(PathBuf, Option<PathBuf>, Environment, Vec<OsString>)> for Consumer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, target, mut environment, args): (
            PathBuf,
            Option<PathBuf>,
            Environment,
            Vec<OsString>,
        ),
    ) -> Result<Self> {
        let root = root.canonicalize()?;
        let target = target.or_else(|| {
            EnvVar::from((&environment, "CARGO_TARGET_DIR"))
                .0
                .map(PathBuf::from)
        });
        let target = match target {
            Some(target) if target.is_absolute() => target,
            Some(target) => root.join(target),
            None => root.join("target"),
        };
        environment
            .values
            .insert(("CARGO_TARGET_DIR").into(), (target.as_os_str()).into());
        Ok(Self {
            root,
            target,
            environment,
            args,
        })
    }
}

impl TryFrom<&Consumer> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(consumer: &Consumer) -> Result<Self> {
        if consumer.args == [OsString::from("--publish")] {
            return Self::try_from(PublishRunner {
                root: &consumer.root,
                target: &consumer.target,
                environment: &consumer.environment,
            });
        }
        let host = consumer.args.iter().any(|arg| arg == "--host");
        let git = consumer.args.iter().any(|arg| arg == "--git");
        if consumer.args.len() != usize::from(host) + usize::from(git) {
            return Err("usage: dx test sdk [--host] [--git] [--publish]".into());
        }
        if host && !git {
            HostConsumer::try_from((
                consumer,
                consumer.root.join("tests/sdk/host").as_path(),
                None,
            ))?;
            return Ok(());
        }
        if !git {
            CoreConsumer::try_from(consumer)?;
            PureConsumer::try_from((consumer, consumer.root.join("tests/sdk/pure").as_path()))?;
            WorkspaceConsumer::try_from((
                consumer,
                consumer.root.join("tests/sdk/core").as_path(),
                "sdk-core",
                None,
            ))?;
            return Ok(());
        }
        GitConsumer::try_from((consumer, host))?;
        Ok(())
    }
}

struct CargoCommand(Command);

impl From<(&Consumer, &[&str])> for CargoCommand {
    fn from((consumer, args): (&Consumer, &[&str])) -> Self {
        let mut command = Command::from(CommandSpec(
            &consumer.environment,
            EnvVar::from((&consumer.environment, "CARGO_BIN"))
                .0
                .unwrap_or(OsStr::new("cargo")),
            &consumer.root,
        ));
        command.current_dir(&consumer.root).args(args);
        Self(command)
    }
}

struct WorkspaceConsumer(());

impl TryFrom<(&Consumer, &Path, &str, Option<&str>)> for WorkspaceConsumer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (consumer, directory, target, revision): (&Consumer, &Path, &str, Option<&str>),
    ) -> Result<Self> {
        let manifest = directory.join("Cargo.toml");
        let mut command = CargoCommand::from((consumer, &["test", "--locked"][..])).0;
        command
            .arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(consumer.target.join(target));
        <()>::try_from(Execution::from(command))?;
        let mut command = CargoCommand::from((
            consumer,
            &["tree", "--locked", "--prefix", "none", "--format", "{p}"][..],
        ))
        .0;
        command.arg("--manifest-path").arg(&manifest);
        let output = Output::try_from(Execution::from(command))?;
        let tree = String::from_utf8(output.stdout)?;
        Graph::try_from((consumer.root.as_path(), "core", tree.as_str()))?;
        if let Some(revision) = revision {
            VerifiedGitLock::try_from((
                String::try_from(vmux_path::BoundedSymlink(
                    (directory.join("Cargo.lock")).as_ref(),
                    16 * 1024 * 1024,
                ))?
                .as_str(),
                revision,
            ))?;
            println!("All SDK packages use the same immutable Git revision");
        }
        println!("Framework consumer uses the public core without Profile or UI dependencies");
        Ok(Self(()))
    }
}

struct HostConsumer(());

impl TryFrom<(&Consumer, &Path, Option<&str>)> for HostConsumer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((consumer, directory, revision): (&Consumer, &Path, Option<&str>)) -> Result<Self> {
        let manifest = directory.join("Cargo.toml");
        let target = consumer.target.join(if revision.is_some() {
            "sdk-host-git"
        } else {
            "sdk-host"
        });
        for (name, namespace) in [
            ("Vmux", "ai.vmux"),
            ("Atlas", "org.example.atlas"),
            ("Atlas", "net.example.atlas"),
        ] {
            let mut command = CargoCommand::from((consumer, &["test", "--locked"][..])).0;
            command
                .arg("--manifest-path")
                .arg(&manifest)
                .arg("--target-dir")
                .arg(&target);
            for key in consumer.environment.values.keys() {
                if key
                    .to_str()
                    .is_some_and(|key| key.starts_with("VMUX_HOST_"))
                {
                    command.env_remove(key);
                }
            }
            command
                .env_remove("VMUX_DATA_DIR")
                .env_remove("VMUX_TEST")
                .env("VMUX_BUILD_PROFILE", "dev")
                .env("VMUX_PROFILE", "host-probe")
                .env("VMUX_HOST_NAME", name)
                .env("VMUX_HOST_NAMESPACE", namespace)
                .env("EXPECTED_NAMESPACE", namespace);
            <()>::try_from(Execution::from(command))?;
        }
        let mut command = CargoCommand::from((
            consumer,
            &["tree", "--locked", "--prefix", "none", "--format", "{p}"][..],
        ))
        .0;
        command.arg("--manifest-path").arg(&manifest);
        let output = Output::try_from(Execution::from(command))?;
        let tree = String::from_utf8(output.stdout)?;
        Graph::try_from((consumer.root.as_path(), "host", tree.as_str()))?;
        if let Some(revision) = revision {
            VerifiedGitLock::try_from((
                String::try_from(vmux_path::BoundedSymlink(
                    (directory.join("Cargo.lock")).as_ref(),
                    16 * 1024 * 1024,
                ))?
                .as_str(),
                revision,
            ))?;
            println!("Host consumer uses one immutable Git SDK revision");
        }
        println!("Host consumer keeps product namespaces isolated without renderer dependencies");
        Ok(Self(()))
    }
}

struct CoreConsumer(());

impl TryFrom<&Consumer> for CoreConsumer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(consumer: &Consumer) -> Result<Self> {
        for (package, features, lib) in [
            ("vmux_ecs", "", true),
            ("vmux_ecs", "contracts", true),
            ("vmux_ecs", "ui", true),
            ("vmux_store", "", true),
            ("vmux_test", "", true),
            ("vmux_page", "host", true),
            ("vmux_window", "", true),
            ("vmux_job", "", true),
            ("vmux_project", "contracts,filesystem", true),
            ("vmux_extension", "filesystem", true),
            ("vmux_flex", "", false),
            ("vmux_flex", "window", true),
            ("vmux_layout", "", true),
            ("vmux_layout", "contracts,geometry", true),
            ("vmux_layout", "store", true),
            ("vmux_lsp", "", true),
        ] {
            let mut command = CargoCommand::from((
                consumer,
                &["test", "--locked", "-p", package, "--no-default-features"][..],
            ))
            .0;
            if !features.is_empty() {
                command.args(["--features", features]);
            }
            if lib {
                command.arg("--lib");
            }
            <()>::try_from(Execution::from(command))?;
        }
        Ok(Self(()))
    }
}

struct PureConsumer(());

impl TryFrom<(&Consumer, &Path)> for PureConsumer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((consumer, directory): (&Consumer, &Path)) -> Result<Self> {
        let manifest = directory.join("Cargo.toml");
        let mut command = CargoCommand::from((consumer, &["test", "--locked"][..])).0;
        command
            .arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(consumer.target.join("sdk-pure"))
            .env("VMUX_SKIP_DX_BUILD", "1");
        <()>::try_from(Execution::from(command))?;
        let mut command = CargoCommand::from((
            consumer,
            &["tree", "--locked", "--prefix", "none", "--format", "{p}"][..],
        ))
        .0;
        command.arg("--manifest-path").arg(&manifest);
        let output = Output::try_from(Execution::from(command))?;
        let tree = String::from_utf8(output.stdout)?;
        Graph::try_from((consumer.root.as_path(), "pure", tree.as_str()))?;
        println!("Pure MIT/Apache-2.0 vmux_sdk consumer compiles without product or CEF crates");
        Ok(Self(()))
    }
}

struct GitOutput(String);

impl TryFrom<(&Consumer, &[&str])> for GitOutput {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((consumer, args): (&Consumer, &[&str])) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&consumer.environment, "git", &consumer.root));
        command.current_dir(&consumer.root).args(args);
        let output = Output::try_from(Execution::from(command))?;
        Ok(Self(String::from_utf8(output.stdout)?.trim().to_owned()))
    }
}

struct GitConsumer(());

impl TryFrom<(&Consumer, bool)> for GitConsumer {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((consumer, host): (&Consumer, bool)) -> Result<Self> {
        let revision = EnvVar::from((&consumer.environment, "VMUX_SDK_REVISION"))
            .0
            .unwrap_or(OsStr::new("HEAD"))
            .to_string_lossy();
        let revision = GitOutput::try_from((
            consumer,
            &["rev-parse", "--verify", &format!("{revision}^{{commit}}")][..],
        ))?
        .0;
        let repository = match EnvVar::from((&consumer.environment, "VMUX_SDK_REPOSITORY")).0 {
            Some(repository) => repository.to_string_lossy().into_owned(),
            None => format!(
                "file://{}",
                GitOutput::try_from((
                    consumer,
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"][..],
                ))?
                .0
            ),
        };
        let temporary = Temporary::try_from((&env::temp_dir(), "vmux-git-consumer"))?;
        let source = consumer.root.join(if host {
            "tests/sdk/host"
        } else {
            "tests/sdk/core"
        });
        if !host {
            CopiedDirectory::try_from((source.join("src"), temporary.path.join("src")))?;
        }
        CopiedDirectory::try_from((source.join("tests"), temporary.path.join("tests")))?;
        CopyFile::try_from((source.join("Cargo.lock"), temporary.path.join("Cargo.lock")))?;
        let manifest = PinnedGitManifest::try_from((
            String::try_from(vmux_path::BoundedSymlink(
                (source.join("Cargo.toml")).as_ref(),
                16 * 1024 * 1024,
            ))?
            .as_str(),
            repository.as_str(),
            revision.as_str(),
        ))?
        .0;
        vmux_path::AtomicPublication::from((
            (temporary.path.join("Cargo.toml")).as_ref(),
            manifest.as_bytes(),
        ))
        .result?;
        let mut command =
            CargoCommand::from((consumer, &["metadata", "--format-version", "1"][..])).0;
        command
            .arg("--manifest-path")
            .arg(temporary.path.join("Cargo.toml"));
        Output::try_from(Execution::from(command))?;
        if host {
            HostConsumer::try_from((consumer, temporary.path.as_path(), Some(revision.as_str())))?;
            return Ok(Self(()));
        }
        WorkspaceConsumer::try_from((
            consumer,
            temporary.path.as_path(),
            "sdk-core-git",
            Some(revision.as_str()),
        ))?;
        Ok(Self(()))
    }
}

struct CopiedDirectory(());

impl TryFrom<(PathBuf, PathBuf)> for CopiedDirectory {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((source, destination): (PathBuf, PathBuf)) -> Result<Self> {
        CreateDir::try_from(destination.clone())?;
        for entry in ReadDir::try_from(source)?.0 {
            let entry = entry?;
            let target = destination.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                Self::try_from((entry.path(), target))?;
            } else {
                CopyFile::try_from((entry.path(), target))?;
            }
        }
        Ok(Self(()))
    }
}

struct QuotedToml(String);

impl From<&str> for QuotedToml {
    fn from(value: &str) -> Self {
        let mut result = String::from("\"");
        for character in value.chars() {
            match character {
                '"' => result.push_str("\\\""),
                '\\' => result.push_str("\\\\"),
                '\n' => result.push_str("\\n"),
                '\r' => result.push_str("\\r"),
                '\t' => result.push_str("\\t"),
                other => result.push(other),
            }
        }
        result.push('"');
        Self(result)
    }
}

struct PinnedGitManifest(String);

impl TryFrom<(&str, &str, &str)> for PinnedGitManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((source, repository, revision): (&str, &str, &str)) -> Result<Self> {
        let repository = QuotedToml::from(repository).0;
        let revision = QuotedToml::from(revision).0;
        let mut result = String::new();
        let mut pinned = 0;
        for line in source.lines() {
            let Some((name, value)) = line.split_once('=') else {
                result.push_str(line);
                result.push('\n');
                continue;
            };
            if !name.trim().starts_with("vmux_") {
                result.push_str(line);
                result.push('\n');
                continue;
            }
            let Some(path) = value.trim().strip_prefix("{ path = \"") else {
                return Err(format!(
                    "SDK dependency {} must be an inline path dependency",
                    name.trim()
                )
                .into());
            };
            let Some((_, rest)) = path.split_once('"') else {
                return Err("Invalid SDK path dependency".into());
            };
            result.push_str(&format!(
                "{}= {{ git = {repository}, rev = {revision}{rest}\n",
                name
            ));
            pinned += 1;
        }
        if pinned == 0 {
            return Err("The consumer must declare SDK dependencies".into());
        }
        Ok(Self(result))
    }
}

struct VerifiedGitLock(());

impl TryFrom<(&str, &str)> for VerifiedGitLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((lock, revision): (&str, &str)) -> Result<Self> {
        let mut name: Option<&str> = None;
        let mut source: Option<&str> = None;
        for line in lock.lines().chain(iter::once("[[package]]")) {
            if line == "[[package]]" {
                if let Some(name) = name.take() {
                    let pkg_source = source.take();
                    if name.starts_with("vmux_")
                        && !pkg_source.is_some_and(|src: &str| {
                            src.starts_with("git+") && src.ends_with(&format!("#{revision}"))
                        })
                    {
                        return Err(format!(
                            "SDK package {name} is not pinned to the tested Git revision"
                        )
                        .into());
                    }
                }
            } else if let Some(value) = line
                .strip_prefix("name = \"")
                .and_then(|value| value.strip_suffix('"'))
            {
                name = Some(value);
            } else if let Some(value) = line
                .strip_prefix("source = \"")
                .and_then(|value| value.strip_suffix('"'))
            {
                source = Some(value);
            }
        }
        Ok(Self(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinning_preserves_features_and_refuses_unsupported_sdk_dependencies() {
        let manifest = "vmux_app = { path = \"../app\", features = [\"ecs\", \"project\"] }\n";
        assert_eq!(
            PinnedGitManifest::try_from((manifest, "file:///repo", "revision"))
                .unwrap()
                .0,
            "vmux_app = { git = \"file:///repo\", rev = \"revision\", features = [\"ecs\", \"project\"] }\n"
        );
        assert!(
            PinnedGitManifest::try_from(("vmux_app = \"1\"\n", "file:///repo", "revision"))
                .is_err()
        );
    }

    #[test]
    fn graph_requires_the_complete_sdk_surface_and_refuses_native_packages() {
        let rule = crate::project_config::ConsumerGraphRule {
            required: [
                "vmux_app",
                "vmux_ecs",
                "vmux_project",
                "vmux_extension",
                "vmux_flex",
                "vmux_layout",
                "vmux_lsp",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            forbidden: ["bevy_cef", "vmux_browser"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let graph = "vmux_app v1\nvmux_ecs v1\nvmux_project v1\nvmux_extension v1\nvmux_flex v1\nvmux_layout v1\nvmux_lsp v1\n";
        assert!(Graph::try_from((graph, &rule)).is_ok());
        for package in graph.lines() {
            let incomplete = graph.replace(&format!("{package}\n"), "");
            assert!(
                Graph::try_from((incomplete.as_str(), &rule)).is_err(),
                "{package}"
            );
        }
        assert!(Graph::try_from((format!("{graph}bevy_cef v1\n").as_str(), &rule)).is_err());
    }

    #[test]
    fn explicit_host_graph_keeps_renderer_and_product_runners_optional() {
        let host_rule = crate::project_config::ConsumerGraphRule {
            required: ["vmux_app", "vmux_profile"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            forbidden: [
                "bevy_cef",
                "vmux_browser",
                "vmux_layout",
                "vmux_editor",
                "vmux_service",
                "vmux_ecs",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        };
        let graph = "vmux_app v1\nvmux_profile v1\nbevy_app v1\nbevy_ecs v1\n";
        assert!(Graph::try_from((graph, &host_rule)).is_ok());
        assert!(Graph::try_from(("vmux_app v1\n", &host_rule)).is_err());
        for native in [
            "bevy_cef",
            "vmux_browser",
            "vmux_layout",
            "vmux_editor",
            "vmux_service",
            "vmux_ecs",
        ] {
            assert!(
                Graph::try_from((format!("{graph}{native} v1\n").as_str(), &host_rule)).is_err(),
                "{native}"
            );
        }
    }

    #[test]
    fn git_lock_refuses_path_sources_and_mixed_sdk_revisions() {
        let lock = "[[package]]\nname = \"vmux_app\"\nsource = \"git+file:///repo#revision\"\n";
        assert!(VerifiedGitLock::try_from((lock, "revision")).is_ok());
        assert!(VerifiedGitLock::try_from((lock, "other")).is_err());
        assert!(
            VerifiedGitLock::try_from(("[[package]]\nname = \"vmux_app\"\n", "revision")).is_err()
        );
    }
}
