use std::ffi::OsStr;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::super::{Completed, Context, Io, LatestRead, ReadFilter, ReadRow, Root, Sequence};
use super::{ArtifactStep, Identity, Key, PrintSlot, ToolchainSlot, TreeSlot};
use crate::Settings;
use crate::ci::io::fs::{Bytes, CapturedSources, Print, Publish, ReadFile, SourceFacts, Written};
use crate::ci::io::process::{Captured, CapturedText};

pub(super) struct DigestPlugin;

impl bevy_app::Plugin for DigestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (key_start, key_capture, key_encode, key_finish)
                .chain()
                .in_set(ArtifactStep::Digest),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    toolchain_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<ToolchainSlot>>,
    print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<PrintSlot>>,
    key_facts_slot_captured_sources:
        Query<'w, 's, ReadRow<CapturedSources>, ReadFilter<KeyFactsSlot>>,
    key_write_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<KeyWriteSlot>>,
    tree_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<TreeSlot>>,
    compiler_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<CompilerSlot>>,
    files_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<FilesSlot>>,
    cargo_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<CargoSlot>>,
    graph_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<GraphSlot>>,
}

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyPhase {
    #[default]
    Compiler,
    Probes,
    Capture,
    Publish,
    Done,
}
#[derive(Component)]
struct CompilerSlot;
#[derive(Component)]
struct CargoSlot;
#[derive(Component)]
struct GraphSlot;
#[derive(Component)]
struct FilesSlot;
#[derive(Component)]
struct KeyFactsSlot;
#[derive(Component)]
struct KeyWriteSlot;

fn key_start(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static Settings,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Key>, Without<Completed>),
    >,
    mut io: Io,
) {
    for (entity, invocation, context, settings, mut sequence) in &mut requests {
        if !(invocation.command == "dx.ci.cli-key") {
            continue;
        }
        io.request(
            entity,
            &mut sequence,
            crate::ci::io::process::Capture::git(
                &context.root,
                &settings.0,
                &["rev-parse", "HEAD^{tree}"],
            ),
            TreeSlot,
        );
        io.request(
            entity,
            &mut sequence,
            ReadFile {
                location: crate::ci::io::fs::Location::new(&context.root, "rust-toolchain.toml"),
                limit: 4096,
            },
            ToolchainSlot,
        );
        io.request(
            entity,
            &mut sequence,
            crate::ci::io::process::Capture::process(&context.root, &settings.0, "rustc", &["-vV"]),
            CompilerSlot,
        );
        io.request(
            entity,
            &mut sequence,
            crate::ci::io::process::Capture::git(&context.root, &settings.0, &["ls-files", "-z"]),
            FilesSlot,
        );
        io.commands
            .entity(entity)
            .insert((Key::default(), KeyPhase::Compiler));
    }
}
fn key_capture(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Settings,
            &'static mut KeyPhase,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, context, settings, mut phase, mut sequence) in &mut requests {
        if *phase == KeyPhase::Compiler {
            let Some(compiler) = LatestRead::from((&results.compiler_slot_captured, entity))
                .0
                .map(|c| CapturedText::try_from(c).map(|text| text.0))
            else {
                continue;
            };
            let compiler = match compiler {
                Ok(value) => value,
                Err(error) => {
                    io.fail(entity, error);
                    continue;
                }
            };
            let Some(host) = compiler
                .lines()
                .find_map(|line| line.strip_prefix("host: "))
            else {
                io.fail(entity, "Missing Rust compiler host");
                continue;
            };
            io.request(
                entity,
                &mut sequence,
                crate::ci::io::process::Capture::process(
                    &context.root,
                    &settings.0,
                    "cargo",
                    &["-V"],
                ),
                CargoSlot,
            );
            let args = [
                "tree",
                "--locked",
                "-p",
                "vmux_cli",
                "--no-default-features",
                "--features",
                "dx,ci-syntax",
                "--target",
                host,
                "--edges",
                "normal,build",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ];
            let tree = crate::ci::io::process::Capture::process(
                &context.root,
                &settings.0,
                "cargo",
                &args,
            );
            io.request(entity, &mut sequence, tree, GraphSlot);
            *phase = KeyPhase::Probes;
            continue;
        }
        if *phase != KeyPhase::Probes {
            continue;
        }
        let Some(listed) = LatestRead::from((&results.files_slot_captured, entity)).0 else {
            continue;
        };
        let Some(graph) = LatestRead::from((&results.graph_slot_captured, entity)).0 else {
            continue;
        };
        let listed = CapturedText::try_from(listed).map(|text| text.0);
        let graph = CapturedText::try_from(graph).map(|text| text.0);
        let (root, paths) = match (listed, graph) {
            (Ok(listed), Ok(graph)) => match super::KeyPaths::try_from((listed, graph, context)) {
                Ok(super::KeyPaths(ctx, paths)) => (ctx.root.clone(), paths),
                Err(error) => {
                    io.fail(entity, error);
                    continue;
                }
            },
            (Err(error), _) | (_, Err(error)) => {
                io.fail(entity, error);
                continue;
            }
        };
        io.request(
            entity,
            &mut sequence,
            SourceFacts {
                root,
                paths,
                target: None,
            },
            KeyFactsSlot,
        );
        *phase = KeyPhase::Capture;
    }
}

fn key_encode(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Settings,
            &'static mut Key,
            &'static mut KeyPhase,
            &'static mut Sequence,
        ),
        (With<Root>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, context, settings, mut key, mut phase, mut sequence) in &mut requests {
        if *phase != KeyPhase::Capture {
            continue;
        }
        let Some(facts) = LatestRead::from((&results.key_facts_slot_captured_sources, entity)).0
        else {
            continue;
        };
        let Some(compiler) = LatestRead::from((&results.compiler_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(cargo) = LatestRead::from((&results.cargo_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(graph) = LatestRead::from((&results.graph_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(tree) = LatestRead::from((&results.tree_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let Some(toolchain) = LatestRead::from((&results.toolchain_slot_bytes, entity)).0 else {
            continue;
        };
        let current =
            match tree.and_then(|tree| Identity::from_inputs(settings, tree, &toolchain.0)) {
                Ok(value) => value,
                Err(error) => {
                    io.fail(entity, error);
                    continue;
                }
            };
        let identity = match (compiler, cargo, graph) {
            (Ok(compiler), Ok(cargo), Ok(graph)) => super::CacheIdentity::try_from((
                current, settings, facts, compiler, cargo, graph, context,
            )),
            (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => Err(error),
        };
        let identity = match identity {
            Ok(value) => value,
            Err(error) => {
                io.fail(entity, error);
                continue;
            }
        };
        let bytes = match serde_json::to_vec(&identity) {
            Ok(bytes) => bytes,
            Err(error) => {
                io.fail(entity, error.to_string());
                continue;
            }
        };
        let output = format!(
            "key=vmux-cli-v2-{}-{}-{}\n",
            identity.os, identity.arch, identity.input
        );
        key.identity = Some(identity);
        io.request(
            entity,
            &mut sequence,
            Publish {
                location: crate::ci::io::fs::Location::new(&context.root, ".vmux/cli-inputs.json"),
                bytes,
                executable: false,
            },
            KeyWriteSlot,
        );
        io.emit(entity, &mut sequence, Print(output.into_bytes()), PrintSlot);
        *phase = KeyPhase::Publish;
    }
}
fn key_finish(
    mut requests: Query<
        '_,
        '_,
        (Entity, &'static mut KeyPhase),
        (With<Root>, With<Key>, Without<Completed>),
    >,
    mut io: Io,
    results: Results,
) {
    for (entity, mut phase) in &mut requests {
        if *phase == KeyPhase::Publish
            && LatestRead::from((&results.key_write_slot_written, entity))
                .0
                .is_some()
            && LatestRead::from((&results.print_slot_written, entity))
                .0
                .is_some()
        {
            *phase = KeyPhase::Done;
            io.commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

pub(super) struct SettingsHashInput(pub(super) Vec<u8>);

impl From<&Settings> for SettingsHashInput {
    fn from(settings: &Settings) -> Self {
        let mut bytes = Vec::new();
        for name in settings.0.names() {
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(value) = settings.0.get(name).and_then(OsStr::to_str) else {
                continue;
            };
            if name.starts_with("CARGO_")
                || name.starts_with("RUSTC")
                || matches!(
                    name,
                    "CC" | "CXX"
                        | "CFLAGS"
                        | "CXXFLAGS"
                        | "AR"
                        | "VMUX_CI_VALIDATION"
                        | "VMUX_BUILD_PROFILE"
                        | "VMUX_HOST_NAME"
                        | "VMUX_TARGET_DESTINATION"
                        | "VMUX_UPDATE_PUBLIC_KEY"
                        | "ImageOS"
                        | "ImageVersion"
                )
            {
                bytes.extend_from_slice(format!("{name}={value}\0").as_bytes());
            }
        }
        Self(bytes)
    }
}
