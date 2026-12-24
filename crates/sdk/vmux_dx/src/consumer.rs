use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::consumer_graph::Graph;
use crate::environment::Environment;
use crate::execution::Execution;
use crate::fs_jobs::{CopyFile, CreateDir, ReadDir};
use crate::publish_audit::PublishRunner;
use crate::temporary::Temporary;

#[derive(Clone)]
pub struct Consumer {
    root: PathBuf,
    target: PathBuf,
    environment: Environment,
}

impl Consumer {
    pub fn new(
        root: PathBuf,
        target: Option<PathBuf>,
        mut environment: Environment,
    ) -> Result<Self> {
        let root = root.canonicalize()?;
        let target = target.or_else(|| std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from));
        let target = match target {
            Some(target) if target.is_absolute() => target,
            Some(target) => root.join(target),
            None => root.join("target"),
        };
        environment.set("CARGO_TARGET_DIR", target.as_os_str());
        Ok(Self {
            root,
            target,
            environment,
        })
    }

    pub fn run(&self, args: &[OsString]) -> Result<()> {
        if args == [OsString::from("--publish")] {
            return PublishRunner::new(&self.root, &self.target, &self.environment).run();
        }
        let host = args.iter().any(|arg| arg == "--host");
        let git = args.iter().any(|arg| arg == "--git");
        if args.len() != usize::from(host) + usize::from(git) {
            return Err("usage: dx test sdk [--host] [--git] [--publish]".into());
        }
        if host && !git {
            return HostConsumer(self.clone()).run(&self.root.join("tests/sdk/host"), None);
        }
        if !git {
            CoreConsumer(self.clone()).run()?;
            PureConsumer(self.clone()).run(&self.root.join("tests/sdk/pure"))?;
            return self.workspace(&self.root.join("tests/sdk/core"), "sdk-core", None);
        }
        GitConsumer(self.clone()).run(host)
    }

    fn workspace(&self, directory: &Path, target: &str, revision: Option<&str>) -> Result<()> {
        let manifest = directory.join("Cargo.toml");
        let mut command = self.cargo(&["test", "--locked"]);
        command
            .arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(self.target.join(target));
        Execution::new(command).run()?;
        let mut command = self.cargo(&["tree", "--locked", "--prefix", "none", "--format", "{p}"]);
        command.arg("--manifest-path").arg(&manifest);
        let output = Execution::new(command).output(None)?;
        Graph::check_named(&self.root, "core", &String::from_utf8(output.stdout)?)?;
        if let Some(revision) = revision {
            VerifiedGitLock::try_from((
                vmux_path::BoundedFile::read_following_symlinks_to_string(
                    directory.join("Cargo.lock"),
                    16 * 1024 * 1024,
                )?
                .as_str(),
                revision,
            ))?;
            println!("All SDK packages use the same immutable Git revision");
        }
        println!("Framework consumer uses the public core without Profile or UI dependencies");
        Ok(())
    }

    fn cargo(&self, args: &[&str]) -> Command {
        let mut command = self.environment.command(
            self.environment
                .get("CARGO_BIN")
                .unwrap_or(std::ffi::OsStr::new("cargo")),
            &self.root,
        );
        command.current_dir(&self.root).args(args);
        command
    }
}

struct HostConsumer(Consumer);

impl HostConsumer {
    fn run(&self, directory: &Path, revision: Option<&str>) -> Result<()> {
        let manifest = directory.join("Cargo.toml");
        let target = self.0.target.join(if revision.is_some() {
            "sdk-host-git"
        } else {
            "sdk-host"
        });
        for (name, namespace) in [
            ("Vmux", "ai.vmux"),
            ("Atlas", "org.example.atlas"),
            ("Atlas", "net.example.atlas"),
        ] {
            let mut command = self.0.cargo(&["test", "--locked"]);
            command
                .arg("--manifest-path")
                .arg(&manifest)
                .arg("--target-dir")
                .arg(&target);
            for key in self.0.environment.names() {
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
            Execution::new(command).run()?;
        }
        let mut command = self
            .0
            .cargo(&["tree", "--locked", "--prefix", "none", "--format", "{p}"]);
        command.arg("--manifest-path").arg(&manifest);
        let output = Execution::new(command).output(None)?;
        Graph::check_named(&self.0.root, "host", &String::from_utf8(output.stdout)?)?;
        if let Some(revision) = revision {
            VerifiedGitLock::try_from((
                vmux_path::BoundedFile::read_following_symlinks_to_string(
                    directory.join("Cargo.lock"),
                    16 * 1024 * 1024,
                )?
                .as_str(),
                revision,
            ))?;
            println!("Host consumer uses one immutable Git SDK revision");
        }
        println!("Host consumer keeps product namespaces isolated without renderer dependencies");
        Ok(())
    }
}

struct CoreConsumer(Consumer);

impl CoreConsumer {
    fn run(&self) -> Result<()> {
        for (package, features, lib) in [
            ("vmux_ecs", "", true),
            ("vmux_ecs", "contracts", true),
            ("vmux_ecs", "ui", true),
            ("vmux_ecs", "store", true),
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
            let mut command =
                self.0
                    .cargo(&["test", "--locked", "-p", package, "--no-default-features"]);
            if !features.is_empty() {
                command.args(["--features", features]);
            }
            if lib {
                command.arg("--lib");
            }
            Execution::new(command).run()?;
        }
        Ok(())
    }
}

struct PureConsumer(Consumer);

impl PureConsumer {
    fn run(&self, directory: &Path) -> Result<()> {
        let manifest = directory.join("Cargo.toml");
        let mut command = self.0.cargo(&["test", "--locked"]);
        command
            .arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(self.0.target.join("sdk-pure"))
            .env("VMUX_SKIP_DX_BUILD", "1");
        Execution::new(command).run()?;
        let mut command = self
            .0
            .cargo(&["tree", "--locked", "--prefix", "none", "--format", "{p}"]);
        command.arg("--manifest-path").arg(&manifest);
        let output = Execution::new(command).output(None)?;
        Graph::check_named(&self.0.root, "pure", &String::from_utf8(output.stdout)?)?;
        println!("Pure MIT/Apache-2.0 vmux_sdk consumer compiles without product or CEF crates");
        Ok(())
    }
}

struct GitConsumer(Consumer);

impl GitConsumer {
    fn git(&self, args: &[&str]) -> Result<String> {
        let mut command = self.0.environment.command("git", &self.0.root);
        command.current_dir(&self.0.root).args(args);
        let output = Execution::new(command).output(None)?;
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    fn run(&self, host: bool) -> Result<()> {
        let revision = self
            .0
            .environment
            .get("VMUX_SDK_REVISION")
            .unwrap_or(std::ffi::OsStr::new("HEAD"))
            .to_string_lossy();
        let revision = self.git(&["rev-parse", "--verify", &format!("{revision}^{{commit}}")])?;
        let repository = match self.0.environment.get("VMUX_SDK_REPOSITORY") {
            Some(repository) => repository.to_string_lossy().into_owned(),
            None => format!(
                "file://{}",
                self.git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?
            ),
        };
        let temporary = Temporary::create(&std::env::temp_dir(), "vmux-git-consumer")?;
        let source = self.0.root.join(if host {
            "tests/sdk/host"
        } else {
            "tests/sdk/core"
        });
        if !host {
            CopiedDirectory::try_from((source.join("src"), temporary.path().join("src")))?;
        }
        CopiedDirectory::try_from((source.join("tests"), temporary.path().join("tests")))?;
        CopyFile::try_from((
            source.join("Cargo.lock"),
            temporary.path().join("Cargo.lock"),
        ))?;
        let manifest = PinnedGitManifest::try_from((
            vmux_path::BoundedFile::read_following_symlinks_to_string(
                source.join("Cargo.toml"),
                16 * 1024 * 1024,
            )?
            .as_str(),
            repository.as_str(),
            revision.as_str(),
        ))?
        .0;
        vmux_path::AtomicFile::write(temporary.path().join("Cargo.toml"), manifest.as_bytes())?;
        let mut command = self.0.cargo(&["metadata", "--format-version", "1"]);
        command
            .arg("--manifest-path")
            .arg(temporary.path().join("Cargo.toml"));
        Execution::new(command).output(None)?;
        if host {
            return HostConsumer(self.0.clone()).run(temporary.path(), Some(&revision));
        }
        self.0
            .workspace(temporary.path(), "sdk-core-git", Some(&revision))
    }
}

struct CopiedDirectory(());

impl TryFrom<(PathBuf, PathBuf)> for CopiedDirectory {
    type Error = Box<dyn std::error::Error + Send + Sync>;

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
    type Error = Box<dyn std::error::Error + Send + Sync>;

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
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((lock, revision): (&str, &str)) -> Result<Self> {
        let mut name: Option<&str> = None;
        let mut source: Option<&str> = None;
        for line in lock.lines().chain(std::iter::once("[[package]]")) {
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
        assert!(Graph::check_rule(graph, &rule).is_ok());
        for package in graph.lines() {
            let incomplete = graph.replace(&format!("{package}\n"), "");
            assert!(Graph::check_rule(&incomplete, &rule).is_err(), "{package}");
        }
        assert!(Graph::check_rule(&format!("{graph}bevy_cef v1\n"), &rule).is_err());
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
        assert!(Graph::check_rule(graph, &host_rule).is_ok());
        assert!(Graph::check_rule("vmux_app v1\n", &host_rule).is_err());
        for native in [
            "bevy_cef",
            "vmux_browser",
            "vmux_layout",
            "vmux_editor",
            "vmux_service",
            "vmux_ecs",
        ] {
            assert!(
                Graph::check_rule(&format!("{graph}{native} v1\n"), &host_rule).is_err(),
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
