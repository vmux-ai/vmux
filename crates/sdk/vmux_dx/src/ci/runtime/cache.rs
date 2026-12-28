use super::ActiveRoot;
use super::sources::Configuration;
use super::{Completed, Context, ForwardArgs, IoRequest, LatestRead, Sequence, Stage};
use crate::ci::runtime::io::cache::{RestoreFiles, StageFiles};
use crate::ci::runtime::io::fs::{
    Bytes, CapturedSources, DirectoryFact, DirectoryProbe, ReadFile, SourceFacts, Written,
};
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use globset::GlobBuilder;
use std::path::PathBuf;
use vmux_ecs::cli::CliInvocation;

pub(super) struct CiCachePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Prepare,
    Execute,
}

impl bevy_app::Plugin for CiCachePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Prepare, Phase::Execute).chain().in_set(Stage::Step),
        )
        .add_systems(Update, (start, load, probe).chain().in_set(Phase::Prepare))
        .add_systems(Update, (transfer, finish).chain().in_set(Phase::Execute));
    }
}

#[derive(Component)]
struct Transfer {
    partition: String,
    restore: bool,
    configuration: Option<Configuration>,
}

struct TransferFiles(Vec<PathBuf>);

impl TryFrom<(&Transfer, &CapturedSources)> for TransferFiles {
    type Error = String;

    fn try_from((transfer, facts): (&Transfer, &CapturedSources)) -> Result<Self, Self::Error> {
        let configuration = transfer
            .configuration
            .as_ref()
            .ok_or("Missing cache configuration")?;
        let mut files = Vec::new();
        if transfer.restore {
            for entry in &facts.entries {
                if entry.directory {
                    continue;
                }
                let relative = entry
                    .name
                    .strip_prefix(&configuration.paths)
                    .map_err(|_| "Cache entry escapes its staging directory")?;
                if relative != std::path::Path::new(&configuration.snapshot)
                    && !relative.starts_with(&configuration.target)
                {
                    return Err("Cache entry is outside its compiler target".into());
                }
                files.push(relative.to_owned());
            }
            return Ok(Self(files));
        }
        let mut patterns = Vec::new();
        for pattern in &configuration.artifacts {
            let excluded = pattern.starts_with('!');
            let pattern = pattern.strip_prefix('!').unwrap_or(pattern);
            let direct = GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .map_err(|error| error.to_string())?
                .compile_matcher();
            let children = GlobBuilder::new(&format!("{pattern}/**"))
                .literal_separator(true)
                .build()
                .map_err(|error| error.to_string())?
                .compile_matcher();
            patterns.push((excluded, direct, children));
        }
        for entry in &facts.entries {
            if entry.directory {
                continue;
            }
            let mut included = false;
            for (excluded, direct, children) in &patterns {
                if direct.is_match(&entry.name) || children.is_match(&entry.name) {
                    included = !excluded;
                }
            }
            if included {
                files.push(entry.name.clone());
            }
        }
        files.push(PathBuf::from(&configuration.snapshot));
        Ok(Self(files))
    }
}

#[derive(Component)]
struct ConfigurationSlot;
#[derive(Component)]
struct DirectorySlot;
#[derive(Component)]
struct FactsSlot;
#[derive(Component)]
struct TransferSlot;
#[derive(Component)]
struct Enumerating;
#[derive(Component)]
struct Scheduled;

fn start(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static CliInvocation,
            &'static Context,
            &'static mut Sequence,
        ),
        (ActiveRoot, Without<Transfer>),
    >,
    mut commands: Commands,
) {
    for (entity, invocation, context, mut sequence) in &mut requests {
        let restore = match invocation.command.as_str() {
            "dx.ci.cache-stage" => false,
            "dx.ci.cache-unstage" => true,
            _ => continue,
        };
        let [partition] = ForwardArgs::from(invocation).0 else {
            commands
                .entity(entity)
                .insert(Completed::from("Cache transfer requires one partition"));
            continue;
        };
        let Some(partition) = partition.to_str() else {
            commands
                .entity(entity)
                .insert(Completed::from("Cache partition must be UTF-8"));
            continue;
        };
        if partition.is_empty()
            || !partition
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
        {
            commands
                .entity(entity)
                .insert(Completed::from("Invalid cache transfer partition"));
            continue;
        }
        commands.spawn(IoRequest::from((
            entity,
            &mut *sequence,
            ReadFile {
                location: crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    format!(".vmux/source-cache-{partition}.json.inputs"),
                ),
                limit: 8 * 1024 * 1024,
            },
            ConfigurationSlot,
        )));
        commands.entity(entity).insert(Transfer {
            partition: partition.into(),
            restore,
            configuration: None,
        });
    }
}

fn load(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static mut Transfer,
            &'static mut Sequence,
        ),
        ActiveRoot,
    >,
    configurations: Query<super::ReadRow<Bytes>, super::ReadFilter<ConfigurationSlot>>,
    mut commands: Commands,
) {
    for (entity, context, mut transfer, mut sequence) in &mut requests {
        if transfer.configuration.is_some() {
            continue;
        }
        let Some(bytes) = LatestRead::from((&configurations, entity)).0 else {
            continue;
        };
        let configuration: Configuration = match serde_json::from_slice(&bytes.0) {
            Ok(value) => value,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Completed::from(error.to_string()));
                continue;
            }
        };
        if configuration.paths != format!(".vmux/workspace-cache-{}", transfer.partition)
            || configuration.snapshot != format!(".vmux/source-cache-{}.json", transfer.partition)
        {
            commands.entity(entity).insert(Completed::from(
                "Cache staging identity differs from its partition",
            ));
            continue;
        }
        if let Err(error) =
            crate::ci::runtime::io::fs::Location::new(&context.root, &configuration.target)
                .resolve()
        {
            commands.entity(entity).insert(Completed::from(error));
            continue;
        }
        if transfer.restore {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                DirectoryProbe(crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    &configuration.paths,
                )),
                DirectorySlot,
            )));
        } else {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                SourceFacts {
                    root: context.root.clone(),
                    paths: Vec::new(),
                    target: Some(PathBuf::from(&configuration.target)),
                },
                FactsSlot,
            )));
            commands.entity(entity).insert(Enumerating);
        }
        transfer.configuration = Some(configuration);
    }
}

fn probe(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Transfer,
            &'static mut Sequence,
        ),
        (ActiveRoot, Without<Enumerating>),
    >,
    directories: Query<super::ReadRow<DirectoryFact>, super::ReadFilter<DirectorySlot>>,
    mut commands: Commands,
) {
    for (entity, context, transfer, mut sequence) in &mut requests {
        let Some(configuration) = &transfer.configuration else {
            continue;
        };
        let Some(directory) = LatestRead::from((&directories, entity)).0 else {
            continue;
        };
        match directory.0 {
            None => {
                commands.entity(entity).insert(Completed(Ok(0)));
            }
            Some(false) => {
                commands.entity(entity).insert(Completed::from(
                    "Compiler cache staging path must be a directory",
                ));
            }
            Some(true) => {
                commands.spawn(IoRequest::from((
                    entity,
                    &mut *sequence,
                    SourceFacts {
                        root: context.root.clone(),
                        paths: Vec::new(),
                        target: Some(PathBuf::from(&configuration.paths)),
                    },
                    FactsSlot,
                )));
                commands.entity(entity).insert(Enumerating);
            }
        }
    }
}

fn transfer(
    mut requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Context,
            &'static Transfer,
            &'static mut Sequence,
        ),
        (ActiveRoot, With<Enumerating>, Without<Scheduled>),
    >,
    facts: Query<super::ReadRow<CapturedSources>, super::ReadFilter<FactsSlot>>,
    mut commands: Commands,
) {
    for (entity, context, transfer, mut sequence) in &mut requests {
        let Some(facts) = LatestRead::from((&facts, entity)).0 else {
            continue;
        };
        let files = match TransferFiles::try_from((transfer, facts)) {
            Ok(TransferFiles(files)) => files,
            Err(error) => {
                commands.entity(entity).insert(Completed::from(error));
                continue;
            }
        };
        let Some(configuration) = transfer.configuration.as_ref() else {
            commands
                .entity(entity)
                .insert(Completed::from("Missing cache configuration"));
            continue;
        };
        let staging =
            crate::ci::runtime::io::fs::Location::new(&context.root, &configuration.paths);
        if transfer.restore {
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                RestoreFiles {
                    source: staging,
                    files,
                },
                TransferSlot,
            )));
        } else {
            let mut locations = Vec::new();
            for file in files {
                locations.push(crate::ci::runtime::io::fs::Location::new(
                    &context.root,
                    file,
                ));
            }
            commands.spawn(IoRequest::from((
                entity,
                &mut *sequence,
                StageFiles {
                    destination: staging,
                    files: locations,
                },
                TransferSlot,
            )));
        }
        commands.entity(entity).insert(Scheduled);
    }
}

fn finish(
    requests: Query<'_, '_, Entity, (ActiveRoot, With<Transfer>, With<Scheduled>)>,
    writes: Query<super::ReadRow<Written>, super::ReadFilter<TransferSlot>>,
    mut commands: Commands,
) {
    for entity in &requests {
        if LatestRead::from((&writes, entity)).0.is_some() {
            commands.entity(entity).insert(Completed(Ok(0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ci::runtime::tests::Fixture;
    use std::fs::File;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn staged_archives_preserve_selected_artifacts_and_links_without_duplicating_registry_dependencies()
     {
        let mut fixture = Fixture::new();
        fixture.cli();
        let manifest = std::fs::read_to_string(
            fixture
                .root()
                .join("crates/product/app/vmux_cli/Cargo.toml"),
        )
        .unwrap();
        fixture.write(
            "crates/product/app/vmux_cli/Cargo.toml",
            format!("{manifest}\n[[example]]\nname = \"demo\"\npath = \"examples/demo.rs\"\n"),
        );
        fixture.write(
            "crates/product/app/vmux_cli/examples/demo.rs",
            "fn main() {}\n",
        );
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
        let outputs = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
        fixture.run("cache-unstage", &["fixture"]).unwrap();
        fixture.write(&outputs["snapshot"], "snapshot bytes");
        fixture.write(
            "target/debug/deps/libvmux_cli-cafe.rlib",
            "workspace artifact",
        );
        fixture.write(
            "target/debug/deps/vmux_cli-cafe.rmeta",
            "workspace metadata",
        );
        fixture.write("target/debug/deps/vmux_cli-cafe", "linked test executable");
        fixture.write("target/debug/examples/demo", "linked example executable");
        fixture.write(
            "target/debug/examples/demo-cafe",
            "hashed example executable",
        );
        fixture.write("target/debug/deps/libserde-cafe.rlib", "registry artifact");
        fixture.write(
            "target/debug/.fingerprint/vmux_cli-cafe/dep-lib-vmux_cli",
            "fingerprint",
        );
        fixture.write(
            "target/debug/build/vmux_cli-cafe/out/native",
            "native artifact",
        );
        fixture.write(
            "target/debug/build/vmux_cli-cafe/out/package.tar.gz",
            "distribution",
        );
        fixture.write(
            "target/debug/incremental/vmux_cli-cafe/cache.bin",
            "incremental",
        );
        fixture.write(
            "target/release/vmux_cli.app/Contents/MacOS/vmux_cli",
            "bundle",
        );
        let artifact = fixture
            .root()
            .join("target/debug/deps/libvmux_cli-cafe.rlib");
        std::fs::set_permissions(&artifact, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mtime = UNIX_EPOCH + Duration::from_secs(1_234_567_890);
        File::options()
            .write(true)
            .open(&artifact)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        std::os::unix::fs::symlink(
            "native",
            fixture
                .root()
                .join("target/debug/build/vmux_cli-cafe/out/link"),
        )
        .unwrap();
        fixture.run("cache-stage", &["fixture"]).unwrap();
        let staging = fixture.root().join(&outputs["paths"]);
        assert_eq!(
            std::fs::read(staging.join("target/debug/deps/libvmux_cli-cafe.rlib")).unwrap(),
            b"workspace artifact"
        );
        assert_eq!(
            std::fs::read(staging.join("target/debug/deps/vmux_cli-cafe.rmeta")).unwrap(),
            b"workspace metadata"
        );
        assert!(!staging.join("target/debug/deps/vmux_cli-cafe").exists());
        assert!(!staging.join("target/debug/examples/demo").exists());
        assert!(!staging.join("target/debug/examples/demo-cafe").exists());
        assert!(
            !staging
                .join("target/debug/deps/libserde-cafe.rlib")
                .exists()
        );
        assert!(
            !staging
                .join("target/debug/incremental/vmux_cli-cafe/cache.bin")
                .exists()
        );
        assert!(
            !staging
                .join("target/debug/build/vmux_cli-cafe/out/package.tar.gz")
                .exists()
        );
        assert!(!staging.join("target/release/vmux_cli.app").exists());
        assert_eq!(
            std::fs::metadata(&artifact).unwrap().ino(),
            std::fs::metadata(staging.join("target/debug/deps/libvmux_cli-cafe.rlib"))
                .unwrap()
                .ino()
        );
        std::fs::remove_dir_all(fixture.root().join("target")).unwrap();
        std::fs::remove_file(fixture.root().join(&outputs["snapshot"])).unwrap();
        fixture.run("cache-unstage", &["fixture"]).unwrap();
        assert_eq!(std::fs::read(&artifact).unwrap(), b"workspace artifact");
        assert_eq!(std::fs::metadata(&artifact).unwrap().mtime(), 1_234_567_890);
        assert_eq!(
            std::fs::metadata(&artifact).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            std::fs::read(fixture.root().join(&outputs["snapshot"])).unwrap(),
            b"snapshot bytes"
        );
        assert_eq!(
            std::fs::read_link(
                fixture
                    .root()
                    .join("target/debug/build/vmux_cli-cafe/out/link")
            )
            .unwrap(),
            std::path::PathBuf::from("native")
        );
        assert!(
            !fixture
                .root()
                .join("target/debug/deps/libserde-cafe.rlib")
                .exists()
        );
        fixture.write(
            &format!("{}/.git/foreign", outputs["paths"]),
            "untrusted entry",
        );
        assert!(
            fixture
                .run("cache-unstage", &["fixture"])
                .unwrap_err()
                .contains("outside its compiler target")
        );
    }

    #[test]
    fn consumer_targets_are_excluded_from_workspace_cache_and_symlinked_roots_are_refused() {
        let mut fixture = Fixture::new();
        fixture.cli();
        for (key, value) in [
            ("VMUX_CACHE_PARTITION", "framework"),
            ("VMUX_CACHE_TARGET", "target"),
            ("VMUX_CACHE_SAVE", "true"),
        ] {
            fixture.environment.set(key, value);
        }
        fixture
            .environment
            .set("GITHUB_SHA", fixture.git(&["rev-parse", "HEAD"]));
        let output = Fixture::outputs(&fixture.run("cache-inputs", &[]).unwrap());
        fixture.write(&output["snapshot"], "snapshot");
        for consumer in ["sdk-core", "sdk-host", "sdk-core-git", "sdk-host-git"] {
            fixture.write(
                &format!("target/{consumer}/debug/deps/libdependency.rlib"),
                "consumer dependency",
            );
            fixture.write(
                &format!("target/{consumer}/debug/incremental/cache.bin"),
                "incremental",
            );
        }
        fixture.run("cache-stage", &["framework"]).unwrap();
        let staging = fixture.root().join(&output["paths"]);
        for consumer in ["sdk-core", "sdk-host", "sdk-core-git", "sdk-host-git"] {
            assert!(
                !staging
                    .join(format!("target/{consumer}/debug/deps/libdependency.rlib"))
                    .exists()
            );
        }
        std::fs::remove_dir_all(&staging).unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), &staging).unwrap();
        assert!(
            fixture
                .run("cache-unstage", &["framework"])
                .unwrap_err()
                .contains("symbolic links")
        );
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}
