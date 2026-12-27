use super::super::{ActiveRoot, CiStepInvocation};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;

use super::super::{
    Completed, Context, EnvText, IoEmit, IoRequest, LatestRead, ReadFilter, ReadRow, Sequence,
};
use super::{FactsSlot, Inputs, ListedSlot, PrintSlot, SourceStep};
use crate::Settings;
use crate::ci::runtime::io::fs::{
    Bytes, CapturedSources, Location, Print, Publish, ReadFile, SourceFacts, Written,
};
use crate::ci::runtime::io::process::{Capture, Captured, CapturedText};

pub(super) struct PlanPlugin;

impl bevy_app::Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inputs_start, inputs_capture, inputs_encode, inputs_finish)
                .chain()
                .in_set(SourceStep::Inputs),
        );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Results<'w, 's> {
    facts_slot_captured_sources: Query<'w, 's, ReadRow<CapturedSources>, ReadFilter<FactsSlot>>,
    workspace_manifest_slot_bytes: Query<'w, 's, ReadRow<Bytes>, ReadFilter<WorkspaceManifestSlot>>,
    configuration_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<ConfigurationSlot>>,
    print_slot_written: Query<'w, 's, ReadRow<Written>, ReadFilter<PrintSlot>>,
    listed_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<ListedSlot>>,
    metadata_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<MetadataSlot>>,
    compiler_slot_captured: Query<'w, 's, ReadRow<Captured>, ReadFilter<CompilerSlot>>,
}

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum InputPhase {
    #[default]
    Probes,
    Facts,
    Publish,
    Printed,
}

#[derive(Component)]
struct MetadataSlot;

#[derive(Component)]
struct CompilerSlot;

#[derive(Component)]
struct WorkspaceManifestSlot;

#[derive(Component)]
struct ConfigurationSlot;

fn inputs_start(
    mut requests: Query<'_, '_, CiStepInvocation, (ActiveRoot, Without<Inputs>)>,
    mut commands: Commands,
) {
    for mut step in &mut requests {
        if !(step.invocation.command == "dx.ci.cache-inputs") {
            continue;
        }
        let (entity, env, scope) = (step.entity, &step.settings.0, step.context.clone());
        let partition = match EnvText::try_from((env, "VMUX_CACHE_PARTITION")) {
            Ok(value) => value.0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        if !partition
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
        {
            commands
                .entity(entity)
                .insert(Completed::from("Invalid CI cache partition"));
            continue;
        }
        let workspace = env
            .get("VMUX_CACHE_WORKSPACE")
            .and_then(OsStr::to_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(".")
            .to_owned();
        let manifest_scope = match Context::try_from((&scope, workspace.as_str())) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let target = env
            .get("VMUX_CACHE_TARGET")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("target"));
        if let Err(error) = Location::new(&scope.root, target.clone()).resolve() {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        let manifest_path = manifest_scope.root.join("Cargo.toml");
        let Some(manifest_path) = manifest_path.to_str() else {
            commands
                .entity(entity)
                .insert(Completed::from("Cargo manifest path must be UTF-8"));
            continue;
        };
        let manifest_job = ReadFile {
            location: Location::new(&manifest_scope.root, "Cargo.toml"),
            limit: 1024 * 1024,
        };
        let meta_args = [
            "metadata",
            "--locked",
            "--no-deps",
            "--format-version=1",
            "--manifest-path",
            manifest_path,
        ];
        let seq = &mut *step.sequence;
        let listed = Capture::git(&scope.root, env, &["ls-files", "-z"]);
        let meta = Capture::process(&scope.root, env, "cargo", &meta_args);
        let compiler = Capture::process(&scope.root, env, "rustc", &["-vV"]);
        commands.spawn(IoRequest::from((
            entity,
            &mut *seq,
            manifest_job,
            WorkspaceManifestSlot,
        )));
        commands.spawn(IoRequest::from((entity, &mut *seq, listed, ListedSlot)));
        commands.spawn(IoRequest::from((entity, &mut *seq, meta, MetadataSlot)));
        commands.spawn(IoRequest::from((entity, &mut *seq, compiler, CompilerSlot)));
        let inputs = Inputs {
            partition,
            workspace,
            target,
            scope_root: scope.root,
        };
        commands.entity(entity).insert((inputs, InputPhase::Probes));
    }
}
fn inputs_capture(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Inputs,
            &'static mut InputPhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, inputs, mut phase, mut sequence) in &mut requests {
        if *phase != InputPhase::Probes {
            continue;
        }
        let Some(listed) = LatestRead::from((&results.listed_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let mut paths = match listed {
            Ok(value) => crate::ci::runtime::sources::NullSeparatedPaths::from(value).0,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let Some(metadata) = LatestRead::from((&results.metadata_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let metadata: Value = match metadata
            .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
        {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let scope = Context {
            root: inputs.scope_root.clone(),
        };
        let extra = match super::InputsManifests(&metadata).manifests(&scope) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        paths.extend(extra);
        paths.sort();
        paths.dedup();
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            SourceFacts {
                root: inputs.scope_root.clone(),
                paths,
                target: Some(inputs.target.clone()),
            },
            FactsSlot,
        )));
        *phase = InputPhase::Facts;
    }
}

fn inputs_encode(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Inputs,
            &'static Settings,
            &'static mut InputPhase,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    mut commands: Commands,
    results: Results,
) {
    for (entity, inputs, settings, mut phase, mut sequence) in &mut requests {
        if *phase != InputPhase::Facts {
            continue;
        }
        let Some(facts) = LatestRead::from((&results.facts_slot_captured_sources, entity)).0 else {
            continue;
        };
        let Some(metadata) = LatestRead::from((&results.metadata_slot_captured, entity)).0 else {
            continue;
        };
        let Some(manifest) = LatestRead::from((&results.workspace_manifest_slot_bytes, entity)).0
        else {
            continue;
        };
        let metadata: Value = match CapturedText::try_from(metadata)
            .and_then(|text| serde_json::from_str(text.0).map_err(|error| error.to_string()))
        {
            Ok(metadata) => metadata,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let Some(compiler) = LatestRead::from((&results.compiler_slot_captured, entity))
            .0
            .map(|c| CapturedText::try_from(c).map(|text| text.0))
        else {
            continue;
        };
        let digest = match compiler
            .and_then(|compiler| super::InputsDigest::try_from((inputs, settings, facts, compiler)))
        {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let configuration = match super::Configuration::try_from((
            inputs,
            settings,
            digest,
            &metadata,
            manifest.0.as_slice(),
        )) {
            Ok(value) => value,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let output = configuration.output().into_bytes();
        let bytes = match serde_json::to_vec(&configuration) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            Publish {
                location: Location::new(
                    &(Context {
                        root: inputs.scope_root.clone(),
                    })
                    .root,
                    format!("{}.inputs", configuration.snapshot),
                ),
                bytes,
                executable: false,
            },
            ConfigurationSlot,
        )));
        commands.spawn(IoEmit::from((
            entity,
            &mut *sequence,
            Print(output),
            PrintSlot,
        )));
        *phase = InputPhase::Publish;
    }
}
fn inputs_finish(
    mut requests: Query<'_, '_, (Entity, &'static mut InputPhase), (ActiveRoot, With<Inputs>)>,
    mut commands: Commands,
    results: Results,
) {
    for (entity, mut phase) in &mut requests {
        if *phase == InputPhase::Publish
            && LatestRead::from((&results.configuration_slot_written, entity))
                .0
                .is_some()
            && LatestRead::from((&results.print_slot_written, entity))
                .0
                .is_some()
        {
            *phase = InputPhase::Printed;
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ArtifactPlan<'a> {
    pub(super) target: &'a Path,
    pub(super) metadata: &'a Value,
    pub(super) profiles: &'a BTreeSet<String>,
}

impl<'a> ArtifactPlan<'a> {
    pub(super) fn for_target(
        target: &'a Path,
        metadata: &'a Value,
        profiles: &'a BTreeSet<String>,
    ) -> Result<BTreeSet<String>, String> {
        Self {
            target,
            metadata,
            profiles,
        }
        .artifacts()
    }

    fn artifacts(self) -> Result<BTreeSet<String>, String> {
        let members = self.metadata["workspace_members"]
            .as_array()
            .ok_or("Missing Cargo workspace members")?;
        let packages = self.metadata["packages"]
            .as_array()
            .ok_or("Missing Cargo workspace packages")?;
        let target = self
            .target
            .to_str()
            .ok_or("Cargo cache target must be UTF-8")?;
        let mut paths = BTreeSet::new();
        let mut count = 0;
        for package in packages {
            if !members.contains(&package["id"]) {
                continue;
            }
            let name = package["name"]
                .as_str()
                .ok_or("Missing Cargo package name")?;
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                return Err("Invalid workspace cache package".into());
            }
            count += 1;
            for profile in self.profiles {
                for output in [
                    format!("{target}/{profile}"),
                    format!("{target}/*/{profile}"),
                ] {
                    paths.insert(format!("{output}/.fingerprint/{name}-*"));
                    paths.insert(format!("{output}/build/{name}-*"));
                    Self::targets(package, &output, &mut paths)?;
                }
            }
        }
        if count == 0 {
            return Err("No workspace packages to cache".into());
        }
        paths.insert(format!("!{target}/**/incremental"));
        paths.insert(format!("!{target}/**/incremental/**"));
        paths.insert(format!("!{target}/**/.cargo-lock"));
        for extension in ["app", "dmg", "zip", "tar", "tar.*"] {
            paths.insert(format!("!{target}/**/*.{extension}"));
            paths.insert(format!("!{target}/**/*.{extension}/**"));
        }
        Ok(paths)
    }

    fn targets(package: &Value, output: &str, paths: &mut BTreeSet<String>) -> Result<(), String> {
        let targets = package["targets"]
            .as_array()
            .ok_or("Missing Cargo package targets")?;
        for target in targets {
            if target["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("example")))
            {
                continue;
            }
            let name = target["name"].as_str().ok_or("Missing Cargo target name")?;
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            {
                return Err("Invalid Cargo target name".into());
            }
            let stem = name.replace('-', "_");
            for path in [
                format!("{output}/deps/{stem}-*.rlib"),
                format!("{output}/deps/{stem}-*.rmeta"),
                format!("{output}/deps/{stem}-*.d"),
                format!("{output}/deps/lib{stem}-*"),
                format!("{output}/{name}*"),
                format!("{output}/lib{stem}*"),
            ] {
                paths.insert(path);
            }
        }
        Ok(())
    }
}

pub(super) struct ArtifactOrder(pub(super) Vec<String>);

impl From<&BTreeSet<String>> for ArtifactOrder {
    fn from(paths: &BTreeSet<String>) -> Self {
        let mut positives = Vec::new();
        let mut exclusions = Vec::new();
        for path in paths {
            if path.starts_with('!') {
                exclusions.push(path.clone());
            } else {
                positives.push(path.clone());
            }
        }
        positives.extend(exclusions);
        Self(positives)
    }
}
