use super::ActiveRoot;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use super::{Completed, Context, ForwardArgs, IoEmit, IoRequest, LatestRead, Sequence, Stage};
use crate::Settings;
use crate::ci::runtime::io::fs::{Print, Written};
use crate::ci::runtime::io::process::{Capture, Captured, CapturedText};
use crate::consumer_graph::Graph;
use crate::environment::{EnvVar, Environment};
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

pub(super) struct CiSdkPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Configure,
    Execute,
}

impl bevy_app::Plugin for CiSdkPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Configure, Phase::Execute)
                .chain()
                .in_set(Stage::Step),
        )
        .add_systems(
            Update,
            (start, configure_core, configure_consumer)
                .chain()
                .in_set(Phase::Configure),
        )
        .add_systems(Update, (advance, finish).chain().in_set(Phase::Execute));
    }
}

#[derive(Component)]
pub(super) struct Sdk {
    suite: String,
    commands: Vec<(PathBuf, Environment, OsString, Vec<OsString>)>,
    graphs: Vec<(usize, bool)>,
    next: usize,
}

impl Sdk {
    pub(super) const PROFILE: (&'static str, &'static str) = ("test-framework", "Test Framework");

    const SUITES: &'static [&'static str] = &[
        "test-framework",
        "test-sdk-ecs",
        "test-sdk-project",
        "test-sdk-extension",
        "test-sdk-flex",
        "test-sdk-layout",
        "test-sdk-lsp",
        "test-sdk-framework",
        "test-sdk-host",
    ];
}

#[derive(Component)]
struct ExecutionSlot;

#[derive(Component)]
struct PrintSlot;

#[derive(Component)]
struct Configured;

#[derive(Component)]
struct Finishing;

fn start(
    requests: Query<'_, '_, (Entity, &'static CliInvocation), (ActiveRoot, Without<Sdk>)>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if !(invocation.command == "dx.ci.sdk-test") {
            continue;
        }
        let arguments = ForwardArgs::from(invocation).0;
        let [suite] = arguments else {
            commands
                .entity(entity)
                .insert(Completed::from("sdk-test requires one suite"));
            continue;
        };
        let Some(suite) = suite.to_str() else {
            commands
                .entity(entity)
                .insert(Completed::from("SDK suite must be UTF-8"));
            continue;
        };
        if !Sdk::SUITES.contains(&suite) {
            commands
                .entity(entity)
                .insert(Completed::from("Unknown SDK suite"));
            continue;
        }
        commands.entity(entity).insert(Sdk {
            suite: suite.into(),
            commands: Vec::new(),
            graphs: Vec::new(),
            next: 0,
        });
    }
}

fn configure_core(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Settings,
            &'static mut Sdk,
        ),
        (ActiveRoot, Without<Configured>),
    >,
    mut commands: Commands,
) {
    for (entity, context, settings, mut sdk) in &mut requests {
        if matches!(sdk.suite.as_str(), "test-sdk-framework" | "test-sdk-host") {
            continue;
        }
        let cargo = EnvVar::from((&settings.0, "CARGO_BIN"))
            .0
            .and_then(|value| value.to_str())
            .unwrap_or("cargo");
        for (suite, package, features, lib) in [
            ("test-sdk-ecs", "vmux_ecs", "", true),
            ("test-sdk-ecs", "vmux_ecs", "contracts", true),
            ("test-sdk-ecs", "vmux_store", "", true),
            ("test-sdk-ecs", "vmux_job", "", true),
            ("test-sdk-ecs", "vmux_sdk", "ecs", true),
            (
                "test-sdk-ecs",
                "vmux_sdk",
                "window,http,transport,server",
                true,
            ),
            (
                "test-sdk-project",
                "vmux_project",
                "contracts,filesystem",
                true,
            ),
            ("test-sdk-extension", "vmux_extension", "filesystem", true),
            ("test-sdk-flex", "vmux_flex", "", false),
            ("test-sdk-flex", "vmux_flex", "window", true),
            ("test-sdk-layout", "vmux_layout", "", true),
            ("test-sdk-layout", "vmux_layout", "contracts,geometry", true),
            ("test-sdk-layout", "vmux_layout", "store", true),
            ("test-sdk-lsp", "vmux_lsp", "", true),
        ] {
            if sdk.suite != "test-framework" && sdk.suite != suite {
                continue;
            }
            let mut arguments = vec!["test", "--locked", "-p", package, "--no-default-features"];
            if !features.is_empty() {
                arguments.extend(["--features", features]);
            }
            if lib {
                arguments.push("--lib");
            }
            let command = Capture::from((&context.root, &settings.0, cargo, &arguments));
            sdk.commands.push((
                command.root,
                command.environment,
                command.program,
                command.arguments,
            ));
        }
        if sdk.suite != "test-framework" {
            commands.entity(entity).insert(Configured);
        }
    }
}

fn configure_consumer(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Settings,
            &'static mut Sdk,
        ),
        (ActiveRoot, Without<Configured>),
    >,
    mut commands: Commands,
) {
    for (entity, context, settings, mut sdk) in &mut requests {
        for (suite, name, host) in [
            ("test-sdk-framework", "core", false),
            ("test-sdk-host", "host", true),
        ] {
            if sdk.suite != "test-framework" && sdk.suite != suite {
                continue;
            }
            let manifest = format!("tests/sdk/{name}/Cargo.toml");
            let target = match EnvVar::from((&settings.0, "CARGO_TARGET_DIR")).0 {
                Some(value) => PathBuf::from(value),
                None => context.root.join("target"),
            };
            let target = target.join(format!("sdk-{name}"));
            let Some(target) = target.to_str() else {
                commands
                    .entity(entity)
                    .insert(Completed::from("SDK target must be UTF-8"));
                break;
            };
            let cargo = EnvVar::from((&settings.0, "CARGO_BIN"))
                .0
                .and_then(|value| value.to_str())
                .unwrap_or("cargo");
            let variants: &[(&str, &str)] = if host {
                &[
                    ("Vmux", "ai.vmux"),
                    ("Atlas", "org.example.atlas"),
                    ("Atlas", "net.example.atlas"),
                ]
            } else {
                &[("", "")]
            };
            for (name, namespace) in variants {
                let mut environment = settings.0.clone();
                if host {
                    for key in settings.0.values.keys() {
                        let Some(key) = key.to_str() else {
                            continue;
                        };
                        if key.starts_with("VMUX_HOST_") {
                            environment.values.remove(OsStr::new(key));
                        }
                    }
                    for key in ["VMUX_DATA_DIR", "VMUX_TEST"] {
                        environment.values.remove(OsStr::new(key));
                    }
                    for (key, value) in [
                        ("VMUX_BUILD_PROFILE", "dev"),
                        ("VMUX_PROFILE", "host-probe"),
                        ("VMUX_HOST_NAME", name),
                        ("VMUX_HOST_NAMESPACE", namespace),
                        ("EXPECTED_NAMESPACE", namespace),
                    ] {
                        environment.values.insert((key).into(), (value).into());
                    }
                }
                let test_args = [
                    "test",
                    "--locked",
                    "--manifest-path",
                    &manifest,
                    "--target-dir",
                    target,
                ];
                sdk.commands.push((
                    context.root.clone(),
                    environment,
                    OsString::from(cargo),
                    test_args.into_iter().map(OsString::from).collect(),
                ));
            }
            let tree_args = [
                "tree",
                "--locked",
                "--prefix",
                "none",
                "--format",
                "{p}",
                "--manifest-path",
                &manifest,
            ];
            sdk.commands.push((
                context.root.clone(),
                settings.0.clone(),
                OsString::from(cargo),
                tree_args.into_iter().map(OsString::from).collect(),
            ));
            let position = sdk.commands.len();
            sdk.graphs.push((position, host));
        }
        commands.entity(entity).insert(Configured);
    }
}

fn advance(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static mut Sdk,
            &'static mut Sequence,
        ),
        (ActiveRoot, With<Configured>, Without<Finishing>),
    >,
    captures: Query<super::ReadRow<Captured>, super::ReadFilter<ExecutionSlot>>,
    mut commands: Commands,
) {
    for (entity, context, mut sdk, mut sequence) in &mut requests {
        if sdk.next > 0 {
            let Some(captured) = LatestRead::from((&captures, entity)).0 else {
                continue;
            };
            let text = match CapturedText::try_from(captured).map(|text| text.0) {
                Ok(text) => text,
                Err(error) => {
                    commands.entity(entity).insert(Completed::from(format!(
                        "{error}\n{}",
                        String::from_utf8_lossy(&captured.0.stdout)
                    )));
                    continue;
                }
            };
            let mut invalid = None;
            for &(position, host) in &sdk.graphs {
                if position != sdk.next {
                    continue;
                }
                let profile = if host { "host" } else { "core" };
                if let Err(error) = Graph::try_from((context.root.as_path(), profile, text)) {
                    invalid = Some(error.to_string());
                }
                break;
            }
            if let Some(error) = invalid {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
            let mut output = captured.0.stdout.clone();
            output.extend(&captured.0.stderr);
            commands.spawn(IoEmit::from((
                entity,
                &mut *sequence,
                Print(output),
                PrintSlot,
            )));
        }
        if sdk.next == sdk.commands.len() {
            commands.entity(entity).insert(Finishing);
            continue;
        }
        let (root, environment, program, arguments) = sdk.commands[sdk.next].clone();
        let command = Capture {
            root,
            environment,
            program,
            arguments,
            input: None,
        };
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            command,
            ExecutionSlot,
        )));
        sdk.next += 1;
    }
}

fn finish(
    requests: Query<'_, '_, Entity, (ActiveRoot, With<Sdk>, With<Finishing>)>,
    prints: Query<super::ReadRow<Written>, super::ReadFilter<PrintSlot>>,
    mut commands: Commands,
) {
    for entity in &requests {
        if LatestRead::from((&prints, entity)).0.is_some() {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use crate::ci::runtime::tests::Fixture;

    struct SdkFixture {
        fixture: Fixture,
    }

    impl SdkFixture {
        fn new(tree: &str, failure: &str) -> Self {
            let mut fixture = Fixture::new();
            fixture.write(
                "vmux.toml",
                r#"
[project]
name = "fixture"
kind = "workspace"

[ci.consumer_graphs.core]
required = ["vmux_app", "vmux_ecs", "vmux_project", "vmux_extension", "vmux_flex", "vmux_layout", "vmux_lsp"]
forbidden = ["bevy_cef", "vmux_browser"]

[ci.consumer_graphs.host]
required = ["vmux_app", "vmux_profile"]
forbidden = ["bevy_cef", "vmux_ecs", "vmux_browser"]
"#,
            );
            fixture.write("sdk-tree", tree);
            fixture.write("bin/cargo", format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> cargo-calls\nprintf '%s|%s|%s|%s\\n' \"${{VMUX_HOST_NAME-}}\" \"${{VMUX_HOST_NAMESPACE-}}\" \"${{VMUX_DATA_DIR-unset}}\" \"${{VMUX_TEST-unset}}\" >> environments\n{failure}\nif [ \"$1\" = tree ]; then case \"$*\" in *tests/sdk/host/Cargo.toml*) if [ -f sdk-host-tree ]; then cat sdk-host-tree; else cat sdk-tree; fi ;; *) cat sdk-tree ;; esac; fi\n"));
            fs::set_permissions(
                fixture.root().join("bin/cargo"),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap();
            let path = crate::environment::EnvVar::from((&fixture.environment, "PATH"))
                .0
                .unwrap()
                .to_string_lossy();
            fixture.environment.values.insert(
                ("PATH").into(),
                (format!("{}:{path}", fixture.root().join("bin").display())).into(),
            );
            Self { fixture }
        }

        fn calls(&self) -> Vec<String> {
            fs::read_to_string(self.fixture.root().join("cargo-calls"))
                .unwrap()
                .lines()
                .map(str::to_string)
                .collect()
        }
    }

    #[test]
    fn framework_preserves_minimal_features_consumers_and_stops_after_a_failed_command() {
        let framework = "vmux_app v1\nvmux_ecs v1\nvmux_project v1\nvmux_extension v1\nvmux_flex v1\nvmux_layout v1\nvmux_lsp v1\n";
        let fixture = SdkFixture::new(framework, "");
        fixture.fixture.write(
            "sdk-host-tree",
            "vmux_app v1\nvmux_profile v1\nbevy_app v1\nbevy_ecs v1\n",
        );
        fixture
            .fixture
            .run("sdk-test", &["test-framework"])
            .unwrap();
        let calls = fixture.calls();
        assert_eq!(calls.len(), 20);
        assert_eq!(
            calls[..14],
            [
                "test --locked -p vmux_ecs --no-default-features --lib",
                "test --locked -p vmux_ecs --no-default-features --features contracts --lib",
                "test --locked -p vmux_store --no-default-features --lib",
                "test --locked -p vmux_job --no-default-features --lib",
                "test --locked -p vmux_sdk --no-default-features --features ecs --lib",
                "test --locked -p vmux_sdk --no-default-features --features window,http,transport,server --lib",
                "test --locked -p vmux_project --no-default-features --features contracts,filesystem --lib",
                "test --locked -p vmux_extension --no-default-features --features filesystem --lib",
                "test --locked -p vmux_flex --no-default-features",
                "test --locked -p vmux_flex --no-default-features --features window --lib",
                "test --locked -p vmux_layout --no-default-features --lib",
                "test --locked -p vmux_layout --no-default-features --features contracts,geometry --lib",
                "test --locked -p vmux_layout --no-default-features --features store --lib",
                "test --locked -p vmux_lsp --no-default-features --lib",
            ]
        );
        let consumers: Vec<_> = calls[14..]
            .iter()
            .map(|call| {
                call.split_whitespace()
                    .take_while(|argument| *argument != "--target-dir")
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        assert_eq!(
            consumers,
            [
                "test --locked --manifest-path tests/sdk/core/Cargo.toml",
                "tree --locked --prefix none --format {p} --manifest-path tests/sdk/core/Cargo.toml",
                "test --locked --manifest-path tests/sdk/host/Cargo.toml",
                "test --locked --manifest-path tests/sdk/host/Cargo.toml",
                "test --locked --manifest-path tests/sdk/host/Cargo.toml",
                "tree --locked --prefix none --format {p} --manifest-path tests/sdk/host/Cargo.toml",
            ]
        );
        let failed = SdkFixture::new(
            "",
            "case \"$*\" in *'--features contracts'*) echo 'assertion details'; echo 'compiler failed' >&2; exit 42 ;; esac",
        );
        let error = failed
            .fixture
            .run("sdk-test", &["test-framework"])
            .unwrap_err();
        assert!(error.contains("compiler failed"));
        assert!(error.contains("assertion details"));
        assert_eq!(failed.calls().len(), 2);
        assert!(failed.fixture.run("sdk-test", &["unknown"]).is_err());
        assert_eq!(failed.calls().len(), 2);
    }

    #[test]
    fn framework_checks_each_consumer_graph_before_accepting_later_work() {
        let framework = "vmux_app v1\nvmux_ecs v1\nvmux_project v1\nvmux_extension v1\nvmux_flex v1\nvmux_layout v1\nvmux_lsp v1\n";
        for (tree, host, count) in [
            (
                format!("{framework}bevy_cef v1\n"),
                "vmux_app v1\nvmux_profile v1\n",
                16,
            ),
            (
                framework.into(),
                "vmux_app v1\nvmux_profile v1\nvmux_ecs v1\n",
                20,
            ),
        ] {
            let fixture = SdkFixture::new(&tree, "");
            fixture.fixture.write("sdk-host-tree", host);
            assert!(
                fixture
                    .fixture
                    .run("sdk-test", &["test-framework"])
                    .is_err()
            );
            assert_eq!(fixture.calls().len(), count);
        }
    }

    #[test]
    fn consumers_keep_graph_refusals_and_host_namespace_isolation() {
        let framework = "vmux_app v1\nvmux_ecs v1\nvmux_project v1\nvmux_extension v1\nvmux_flex v1\nvmux_layout v1\nvmux_lsp v1\n";
        let fixture = SdkFixture::new(framework, "");
        fixture
            .fixture
            .run("sdk-test", &["test-sdk-framework"])
            .unwrap();
        assert_eq!(fixture.calls().len(), 2);
        for tree in [
            format!("{framework}bevy_cef v1\n"),
            framework.replace("vmux_lsp v1\n", ""),
            "vmux_app v1\n".into(),
        ] {
            let fixture = SdkFixture::new(&tree, "");
            assert!(
                fixture
                    .fixture
                    .run("sdk-test", &["test-sdk-framework"])
                    .is_err()
            );
        }
        let mut host = SdkFixture::new(
            "vmux_app v1\nvmux_profile v1\nbevy_app v1\nbevy_ecs v1\n",
            "",
        );
        for (key, value) in [
            ("VMUX_HOST_NAME", "Inherited"),
            ("VMUX_HOST_NAMESPACE", "inherited"),
            ("VMUX_DATA_DIR", "shared-data"),
            ("VMUX_TEST", "1"),
        ] {
            host.fixture
                .environment
                .values
                .insert((key).into(), (value).into());
        }
        host.fixture.run("sdk-test", &["test-sdk-host"]).unwrap();
        assert_eq!(host.calls().len(), 4);
        let environments = fs::read_to_string(host.fixture.root().join("environments")).unwrap();
        assert_eq!(
            environments.lines().take(3).collect::<Vec<_>>(),
            [
                "Vmux|ai.vmux|unset|unset",
                "Atlas|org.example.atlas|unset|unset",
                "Atlas|net.example.atlas|unset|unset"
            ]
        );
        let forbidden = SdkFixture::new("vmux_app v1\nvmux_profile v1\nvmux_ecs v1\n", "");
        assert!(
            forbidden
                .fixture
                .run("sdk-test", &["test-sdk-host"])
                .is_err()
        );
    }
}
