use super::Preparing;
use crate::store::Receipt;
use std::collections::BTreeMap;
use std::path::Path;
use vmux_ecs::{OperationBundle, OperationRetained, OperationTarget};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::lsp::InstallPhase;
use vmux_ecs::OperationState;
use vmux_job::BlockingTaskFailed;
use vmux_os::installer::temporary::TemporaryDirectory;
use vmux_tool::io::{Execute, ExecuteOutcome};

use super::{
    Downloading, ExecutableFor, Executing, Extracting, Files, InstallStage, Outcome, Progress,
    SelectedAsset, Source, Toolchain, Venv,
};
use crate::archive::ArchiveKind;
use crate::install_io::{DownloadOutcome, Extract, ExtractOutcome, MakeExecutable};
use crate::package_path::PackagePath;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum AcquirePhase {
    Toolchain,
    Artifact,
}

pub(super) struct AcquirePlugin;

impl Plugin for AcquirePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (AcquirePhase::Toolchain, AcquirePhase::Artifact)
                .chain()
                .in_set(InstallStage::Acquire),
        )
        .add_systems(
            Update,
            (executed, toolchain)
                .chain()
                .in_set(AcquirePhase::Toolchain),
        )
        .add_systems(
            Update,
            (downloaded, extracted, executable)
                .chain()
                .in_set(AcquirePhase::Artifact),
        );
    }
}

struct ToolchainPlan<'a> {
    purl: &'a crate::purl::Purl,
    package: &'a Path,
    venv: bool,
}

impl From<ToolchainPlan<'_>> for (String, Vec<String>, Vec<(String, String)>) {
    fn from(plan: ToolchainPlan<'_>) -> Self {
        let purl = plan.purl;
        let package = plan.package;
        let version = purl.version.as_deref().unwrap_or("latest");
        let name = match &purl.namespace {
            Some(namespace) => format!("{namespace}/{}", purl.name),
            None => purl.name.clone(),
        };
        let mut environment = Vec::new();
        let (program, arguments) = match purl.kind.as_str() {
            "npm" => (
                "npm".into(),
                vec![
                    "install".into(),
                    "--prefix".into(),
                    package.to_string_lossy().into_owned(),
                    "--".into(),
                    format!("{name}@{version}"),
                ],
            ),
            "cargo" => {
                let mut arguments = vec![
                    "install".into(),
                    "--root".into(),
                    package.to_string_lossy().into_owned(),
                ];
                if let Some(version) = &purl.version {
                    arguments.extend(["--version".into(), version.clone()]);
                }
                if let Some(features) = purl.qualifiers.get("features")
                    && !features.is_empty()
                {
                    arguments.extend(["--features".into(), features.clone()]);
                }
                if purl.qualifiers.get("locked").is_some_and(|v| v == "true") {
                    arguments.push("--locked".into());
                }
                arguments.push("--".into());
                arguments.push(purl.name.clone());
                ("cargo".into(), arguments)
            }
            "golang" => {
                environment.push((
                    "GOBIN".into(),
                    package.join("bin").to_string_lossy().into_owned(),
                ));
                let target = match &purl.subpath {
                    Some(subpath) => format!("{name}/{subpath}@{version}"),
                    None => format!("{name}@{version}"),
                };
                ("go".into(), vec!["install".into(), target])
            }
            "pypi" if !plan.venv => (
                "python3".into(),
                vec![
                    "-m".into(),
                    "venv".into(),
                    package.join("venv").to_string_lossy().into_owned(),
                ],
            ),
            "pypi" => {
                let spec = match &purl.version {
                    Some(version) => format!("{}=={version}", purl.name),
                    None => purl.name.clone(),
                };
                (
                    package.join("venv/bin/pip").to_string_lossy().into_owned(),
                    vec!["install".into(), "--".into(), spec],
                )
            }
            _ => unreachable!(),
        };
        (program, arguments, environment)
    }
}

fn toolchain(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Source,
            &'static TemporaryDirectory,
            &'static OperationState,
            Has<Venv>,
        ),
        (
            With<Toolchain>,
            Without<Preparing>,
            Without<Executing>,
            Without<Files>,
            Without<Outcome>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, source, staging, state, venv) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let package = staging.path.join("package");
        let (program, arguments, environment) = (ToolchainPlan {
            purl: &source.purl,
            package: &package,
            venv,
        })
        .into();
        commands.entity(entity).insert((
            Progress::from((source, InstallPhase::Downloading, None, program.as_str())),
            Executing,
            Execute {
                program,
                arguments,
                environment,
                timeout: std::time::Duration::from_secs(1200),
            },
        ));
    }
}

fn executed(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Source,
            Option<&'static ExecuteOutcome>,
            Option<&'static BlockingTaskFailed<ExecuteOutcome>>,
            &'static OperationState,
            Has<Venv>,
        ),
        (
            With<Executing>,
            Or<(
                With<ExecuteOutcome>,
                With<BlockingTaskFailed<ExecuteOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, source, outcome, failed, state, venv) in &requests {
        commands.entity(entity).remove::<(
            Executing,
            ExecuteOutcome,
            BlockingTaskFailed<ExecuteOutcome>,
        )>();
        if *state != OperationState::Running {
            continue;
        }
        let error = match (outcome, failed) {
            (Some(ExecuteOutcome(Ok(Some(output)))), _) if output.0.status.success() => None,
            (Some(ExecuteOutcome(Ok(Some(output)))), _) => Some(format!(
                "toolchain failed ({}): {}",
                output.0.status,
                String::from_utf8_lossy(&output.0.stderr)
            )),
            (Some(ExecuteOutcome(Ok(None))), _) => Some(format!(
                "requires {}",
                source.purl.toolchain().unwrap_or("toolchain")
            )),
            (Some(ExecuteOutcome(Err(error))), _) => Some(error.clone()),
            (None, Some(failed)) => Some(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((Outcome(Err(error)), OperationState::Failed));
        } else if source.purl.kind == "pypi" && !venv {
            commands.entity(entity).insert(Venv);
        } else {
            commands.entity(entity).remove::<Toolchain>().insert(Files);
        }
    }
}

fn downloaded(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Source,
            &'static SelectedAsset,
            &'static TemporaryDirectory,
            Option<&'static DownloadOutcome>,
            Option<&'static BlockingTaskFailed<DownloadOutcome>>,
            &'static OperationState,
        ),
        (
            With<Downloading>,
            Or<(
                With<DownloadOutcome>,
                With<BlockingTaskFailed<DownloadOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, source, selected, staging, outcome, failed, state) in &requests {
        commands.entity(entity).remove::<(
            Downloading,
            DownloadOutcome,
            BlockingTaskFailed<DownloadOutcome>,
        )>();
        if *state != OperationState::Running {
            continue;
        }
        match (outcome, failed) {
            (Some(DownloadOutcome(Ok(()))), _) => {
                commands.entity(entity).insert((
                    Progress::from((source, InstallPhase::Extracting, None, "extracting")),
                    Extracting,
                    Extract {
                        staging: staging.clone(),
                        relative: AsRef::<Path>::as_ref(&selected.asset.file).to_path_buf(),
                        kind: ArchiveKind::from(AsRef::<str>::as_ref(&selected.asset.file)),
                        single_name: AsRef::<str>::as_ref(&selected.binary).to_string(),
                    },
                ));
            }
            (Some(DownloadOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error.clone())), OperationState::Failed));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    Outcome(Err(failed.error.to_string())),
                    OperationState::Failed,
                ));
            }
            (None, None) => {}
        }
    }
}

fn extracted(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            Option<&'static ExtractOutcome>,
            Option<&'static BlockingTaskFailed<ExtractOutcome>>,
            &'static OperationState,
        ),
        (
            With<Extracting>,
            Or<(
                With<ExtractOutcome>,
                With<BlockingTaskFailed<ExtractOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state) in &requests {
        commands.entity(entity).remove::<(
            Extracting,
            ExtractOutcome,
            BlockingTaskFailed<ExtractOutcome>,
        )>();
        if *state != OperationState::Running {
            continue;
        }
        match (outcome, failed) {
            (Some(ExtractOutcome(Ok(()))), _) => {
                commands.entity(entity).insert(Files);
            }
            (Some(ExtractOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error.clone())), OperationState::Failed));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    Outcome(Err(failed.error.to_string())),
                    OperationState::Failed,
                ));
            }
            (None, None) => {}
        }
    }
}

fn executable(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Source,
            &'static TemporaryDirectory,
            Option<&'static SelectedAsset>,
            &'static OperationState,
        ),
        (With<Files>, Without<Receipt>, Without<Outcome>),
    >,
    mut commands: Commands,
) {
    for (entity, source, staging, asset, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let mut links = BTreeMap::new();
        let mut failure = None;
        if let Some(asset) = asset {
            if source.bin.is_empty() {
                links.insert(source.name.clone(), asset.binary.clone());
            } else {
                for (name, template) in &source.bin {
                    let binary: &str = asset.binary.as_ref();
                    let file = template
                        .replace("{{source.asset.bin}}", binary)
                        .replace("{{source.asset.file}}", binary);
                    match PackagePath::try_from(file.as_str()) {
                        Ok(file) => {
                            links.insert(name.clone(), file);
                        }
                        Err(error) => {
                            failure = Some(error.to_string());
                            break;
                        }
                    }
                }
            }
        } else {
            let prefix = match source.purl.kind.as_str() {
                "npm" => "node_modules/.bin/",
                "pypi" => "venv/bin/",
                "cargo" | "golang" => "bin/",
                _ => unreachable!(),
            };
            let names = if source.bin.is_empty() {
                vec![source.name.clone()]
            } else {
                source.bin.keys().cloned().collect()
            };
            for name in names {
                match PackagePath::try_from(format!("{prefix}{}", name.as_ref()).as_str()) {
                    Ok(file) => {
                        links.insert(name, file);
                    }
                    Err(error) => {
                        failure = Some(error.to_string());
                        break;
                    }
                }
            }
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .insert((Outcome(Err(error)), OperationState::Failed));
            continue;
        }
        for file in links.values() {
            commands.spawn((
                ExecutableFor(entity),
                OperationBundle::named("lsp.package.executable").running(),
                OperationRetained,
                OperationTarget::new(entity),
                MakeExecutable {
                    staging: staging.clone(),
                    relative: AsRef::<Path>::as_ref(file).to_path_buf(),
                },
            ));
        }
        commands.entity(entity).insert((
            Progress::from((source, InstallPhase::Linking, None, "linking")),
            Receipt {
                name: source.name.clone(),
                version: source.purl.version.clone(),
                source_id: source.id.clone(),
                bin: links,
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purl::Purl;
    use std::path::Path;

    #[test]
    fn toolchain_commands_wire_subpath_qualifiers_and_scoped_npm() {
        let pkg = Path::new("/tmp/pkg");

        let gopls = Purl::parse("pkg:golang/golang.org/x/tools@v0.16.2#gopls").unwrap();
        let (prog, args, env): (String, Vec<String>, Vec<(String, String)>) = (ToolchainPlan {
            purl: &gopls,
            package: pkg,
            venv: false,
        })
        .into();
        assert_eq!(prog, "go");
        assert_eq!(args, vec!["install", "golang.org/x/tools/gopls@v0.16.2"]);
        assert_eq!(env, vec![("GOBIN".into(), "/tmp/pkg/bin".into())]);

        let taplo = Purl::parse("pkg:cargo/taplo-cli@0.9.3?features=lsp&locked=true").unwrap();
        let (prog, args, env): (String, Vec<String>, Vec<(String, String)>) = (ToolchainPlan {
            purl: &taplo,
            package: pkg,
            venv: false,
        })
        .into();
        assert_eq!(prog, "cargo");
        assert_eq!(
            args,
            vec![
                "install",
                "--root",
                "/tmp/pkg",
                "--version",
                "0.9.3",
                "--features",
                "lsp",
                "--locked",
                "--",
                "taplo-cli",
            ]
        );
        assert!(env.is_empty());

        let npm = Purl::parse("pkg:npm/%40tailwindcss/language-server@0.0.27").unwrap();
        let (prog, args, env): (String, Vec<String>, Vec<(String, String)>) = (ToolchainPlan {
            purl: &npm,
            package: pkg,
            venv: false,
        })
        .into();
        assert_eq!(prog, "npm");
        assert_eq!(
            args,
            vec![
                "install",
                "--prefix",
                "/tmp/pkg",
                "--",
                "@tailwindcss/language-server@0.0.27",
            ]
        );
        assert!(env.is_empty());
    }
}
