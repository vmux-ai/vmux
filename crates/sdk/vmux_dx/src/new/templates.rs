use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliOutcome;

use super::{
    GeneratedFile, GeneratedFiles, ScaffoldError, ScaffoldFailure, ScaffoldPlanned,
    ScaffoldRequest, ScaffoldSet, ScaffoldTarget, TargetDir, TargetKind, TargetName,
    WorkspaceMemberHint,
};

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const RESERVED_MODULE_NAMES: &[&str] = &[
    "driver",
    "drivers",
    "helper",
    "helpers",
    "lib",
    "main",
    "mod",
    "page_state",
    "plugin",
    "systems",
    "tools",
    "util",
    "utils",
    "view",
];

const APP_MAIN_TEMPLATE: &str = r#"use bevy_app::{App, MinimalPlugins, Plugin, Startup, Update};
use bevy_ecs::prelude::*;

fn main() {
    App::new()
        .add_plugins((MinimalPlugins, __PASCAL__Plugin))
        .run();
}

pub struct __PASCAL__Plugin;

impl Plugin for __PASCAL__Plugin {
    fn build(&self, app: &mut App) {
        app.add_message::<__PASCAL__Started>()
            .add_systems(Startup, seed)
            .add_systems(Update, advance);
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct __PASCAL__Item {
    pub label: String,
    pub ready: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct __PASCAL__Started {
    pub entity: Entity,
}

fn seed(mut commands: Commands) {
    commands.spawn(__PASCAL__Item {
        label: "__NAME__".to_owned(),
        ready: false,
    });
}

fn advance(
    mut items: Query<(Entity, &mut __PASCAL__Item)>,
    mut started: MessageWriter<__PASCAL__Started>,
) {
    for (entity, mut item) in &mut items {
        if !item.ready {
            item.ready = true;
            started.write(__PASCAL__Started { entity });
        }
    }
}
"#;

const APP_SMOKE_TEMPLATE: &str = r#"use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct SmokeReady(bool);

fn mark_ready(mut items: Query<&mut SmokeReady>) {
    for mut item in &mut items {
        item.0 = true;
    }
}

#[test]
fn app_smoke_runs_ecs_schedule() {
    let mut app = App::new();
    app.add_systems(Update, mark_ready);
    let entity = app.world_mut().spawn(SmokeReady(false)).id();
    app.update();
    let state = app.world().get::<SmokeReady>(entity);
    assert_eq!(state, Some(&SmokeReady(true)));
}
"#;

const CRATE_LIB_TEMPLATE: &str = r#"use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_feature::manifest::FeaturePlugin;

#[cfg(test)]
mod tests;

pub struct __PASCAL__Plugin;

impl Plugin for __PASCAL__Plugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::new(Feature::MANIFEST))
            .add_message::<Activated>()
            .add_systems(Update, sync);
    }
}

#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub active: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Activated {
    pub entity: Entity,
}

fn sync(mut entries: Query<(Entity, &mut Entry)>, mut activated: MessageWriter<Activated>) {
    for (entity, mut entry) in &mut entries {
        if !entry.active {
            entry.active = true;
            activated.write(Activated { entity });
        }
    }
}
"#;

const CRATE_TESTS_TEMPLATE: &str = r#"use bevy_app::App;
use bevy_ecs::message::Messages;

use super::{Activated, Entry, __PASCAL__Plugin};

#[test]
fn plugin_activates_entries() {
    let mut app = App::new();
    app.add_plugins(__PASCAL__Plugin);
    let entity = app.world_mut().spawn(Entry { active: false }).id();
    app.update();

    let state = app.world().get::<Entry>(entity);
    assert_eq!(state, Some(&Entry { active: true }));

    let emitted: Vec<Activated> = app
        .world_mut()
        .resource_mut::<Messages<Activated>>()
        .drain()
        .collect();
    assert_eq!(emitted, vec![Activated { entity }]);
}
"#;

const PLUGIN_MODULE_TEMPLATE: &str = r#"use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[cfg(test)]
mod tests;

pub struct __PASCAL__Plugin;

impl Plugin for __PASCAL__Plugin {
    fn build(&self, app: &mut App) {
        app.add_message::<__PASCAL__Completed>()
            .add_systems(Update, process);
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct __PASCAL__Task {
    pub done: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct __PASCAL__Completed {
    pub entity: Entity,
}

fn process(
    mut tasks: Query<(Entity, &mut __PASCAL__Task)>,
    mut completed: MessageWriter<__PASCAL__Completed>,
) {
    for (entity, mut task) in &mut tasks {
        if !task.done {
            task.done = true;
            completed.write(__PASCAL__Completed { entity });
        }
    }
}
"#;

const PLUGIN_TESTS_TEMPLATE: &str = r#"use bevy_app::App;
use bevy_ecs::message::Messages;

use super::{__PASCAL__Completed, __PASCAL__Plugin, __PASCAL__Task};

#[test]
fn plugin_processes_pending_tasks() {
    let mut app = App::new();
    app.add_plugins(__PASCAL__Plugin);
    let entity = app.world_mut().spawn(__PASCAL__Task { done: false }).id();
    app.update();

    let state = app.world().get::<__PASCAL__Task>(entity);
    assert_eq!(state, Some(&__PASCAL__Task { done: true }));

    let emitted: Vec<__PASCAL__Completed> = app
        .world_mut()
        .resource_mut::<Messages<__PASCAL__Completed>>()
        .drain()
        .collect();
    assert_eq!(emitted, vec![__PASCAL__Completed { entity }]);
}
"#;

pub(super) struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (plan_app, plan_crate, plan_module).in_set(ScaffoldSet::Plan),
        );
    }
}

type PlanFilter = (Without<ScaffoldPlanned>, Without<CliOutcome>);

fn plan_app(requests: Query<(Entity, &ScaffoldRequest), PlanFilter>, mut commands: Commands) {
    for (entity, request) in &requests {
        if request.kind != TargetKind::App {
            continue;
        }
        let input = request.name.as_str();
        let mut bytes = input.bytes();
        let valid_chars = bytes.next().is_some_and(|first| {
            let mut prev_sep = false;
            first.is_ascii_lowercase()
                && input.len() <= 64
                && !input.ends_with(['_', '-'])
                && bytes.all(|byte| {
                    let is_sep = matches!(byte, b'_' | b'-');
                    let ok = (byte.is_ascii_lowercase() || byte.is_ascii_digit() || is_sep)
                        && !(prev_sep && is_sep);
                    prev_sep = is_sep;
                    ok
                })
        });
        let snake = input.replace('-', "_");
        if !valid_chars || RUST_KEYWORDS.contains(&input) || RUST_KEYWORDS.contains(&snake.as_str())
        {
            let error = ScaffoldError::InvalidAppName(request.name.clone());
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        }
        let target_dir = request.dir.join(input);
        if target_dir.exists() || target_dir.symlink_metadata().is_ok() {
            let error = ScaffoldError::TargetAlreadyExists(target_dir);
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        }
        let mut pascal = String::with_capacity(input.len());
        for segment in input.split(['_', '-']).filter(|part| !part.is_empty()) {
            let mut chars = segment.chars();
            if let Some(first) = chars.next() {
                pascal.push(first.to_ascii_uppercase());
                pascal.push_str(chars.as_str());
            }
        }
        let version = env!("CARGO_PKG_VERSION");
        let files = vec![
            GeneratedFile {
                relative: PathBuf::from("Cargo.toml"),
                contents: format!(
                    "[package]\nname = \"{input}\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT OR Apache-2.0\"\n\n[dependencies]\nbevy_app = \"0.20\"\nbevy_ecs = \"0.20\"\nvmux_sdk = {{ version = \"{version}\", features = [\"ecs\"] }}\n"
                ),
            },
            GeneratedFile {
                relative: PathBuf::from("src/main.rs"),
                contents: APP_MAIN_TEMPLATE
                    .replace("__PASCAL__", &pascal)
                    .replace("__NAME__", input),
            },
            GeneratedFile {
                relative: PathBuf::from("src/vmux.ron"),
                contents: format!(
                    "(\n    flags: [\n        (\n            key: \"{snake}.enabled\",\n            default: true,\n            owner: \"{input}\",\n            description: \"Enable {input} application capabilities\",\n        ),\n    ],\n)\n"
                ),
            },
            GeneratedFile {
                relative: PathBuf::from("tests/smoke.rs"),
                contents: APP_SMOKE_TEMPLATE.to_owned(),
            },
        ];
        commands.spawn((
            ScaffoldTarget,
            ChildOf(entity),
            TargetKind::App,
            TargetName(request.name.clone()),
            TargetDir(target_dir),
            GeneratedFiles(files),
            WorkspaceMemberHint(None),
        ));
        commands.entity(entity).insert(ScaffoldPlanned);
    }
}

fn plan_crate(requests: Query<(Entity, &ScaffoldRequest), PlanFilter>, mut commands: Commands) {
    for (entity, request) in &requests {
        let (member_prefix, license, feature_path, categories, features_section, kind_label) =
            match request.kind {
                TargetKind::SdkCrate => (
                    "crates/sdk",
                    "MIT OR Apache-2.0",
                    "../vmux_feature",
                    "[\"development-tools\"]",
                    "",
                    "SDK",
                ),
                TargetKind::FeatureCrate => (
                    "crates/product/feature",
                    "GPL-3.0-or-later",
                    "../../../sdk/vmux_feature",
                    "[\"gui\"]",
                    "\n[features]\ndefault = [\"host\"]\nhost = []\n",
                    "feature",
                ),
                TargetKind::App | TargetKind::Plugin => continue,
            };
        let input = request.name.as_str();
        let noun = input.strip_prefix("vmux_").filter(|noun| {
            let mut bytes = noun.bytes();
            bytes.next().is_some_and(|first| {
                first.is_ascii_lowercase()
                    && input.len() <= 64
                    && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            }) && !RUST_KEYWORDS.contains(noun)
        });
        let Some(noun) = noun else {
            let error = ScaffoldError::InvalidCrateName(request.name.clone());
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        };
        let member = format!("{member_prefix}/{input}");
        let target_dir = request.dir.join(&member);
        if target_dir.exists() || target_dir.symlink_metadata().is_ok() {
            let error = ScaffoldError::TargetAlreadyExists(target_dir);
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        }
        let mut pascal = String::with_capacity(noun.len());
        let mut chars = noun.chars();
        if let Some(first) = chars.next() {
            pascal.push(first.to_ascii_uppercase());
            pascal.push_str(chars.as_str());
        }
        let version = env!("CARGO_PKG_VERSION");
        let files = vec![
            GeneratedFile {
                relative: PathBuf::from("Cargo.toml"),
                contents: format!(
                    "[package]\nname = \"{input}\"\ndescription = \"{pascal} {kind_label} crate for Vmux\"\nversion.workspace = true\nedition.workspace = true\nlicense = \"{license}\"\nhomepage.workspace = true\nrepository.workspace = true\nkeywords = [\"{noun}\", \"bevy\", \"ecs\", \"vmux\"]\ncategories = {categories}\n{features_section}\n[dependencies]\nbevy_app = {{ workspace = true }}\nbevy_ecs = {{ workspace = true }}\nvmux_feature = {{ version = \"={version}\", path = \"{feature_path}\", default-features = false, features = [\"ecs\"] }}\n\n[lints]\nworkspace = true\n"
                ),
            },
            GeneratedFile {
                relative: PathBuf::from("src/lib.rs"),
                contents: CRATE_LIB_TEMPLATE.replace("__PASCAL__", &pascal),
            },
            GeneratedFile {
                relative: PathBuf::from("src/vmux.ron"),
                contents: format!(
                    "(\n    flags: [\n        (\n            key: \"{noun}.enabled\",\n            default: true,\n            owner: \"vmux\",\n            description: \"Enable {input} {kind_label} capabilities\",\n        ),\n    ],\n)\n"
                ),
            },
            GeneratedFile {
                relative: PathBuf::from("src/tests.rs"),
                contents: CRATE_TESTS_TEMPLATE.replace("__PASCAL__", &pascal),
            },
        ];
        commands.spawn((
            ScaffoldTarget,
            ChildOf(entity),
            request.kind,
            TargetName(request.name.clone()),
            TargetDir(target_dir),
            GeneratedFiles(files),
            WorkspaceMemberHint(Some(member)),
        ));
        commands.entity(entity).insert(ScaffoldPlanned);
    }
}

fn plan_module(requests: Query<(Entity, &ScaffoldRequest), PlanFilter>, mut commands: Commands) {
    for (entity, request) in &requests {
        if request.kind != TargetKind::Plugin {
            continue;
        }
        let input = request.name.as_str();
        let mut bytes = input.bytes();
        let valid_chars = bytes.next().is_some_and(|first| {
            let mut prev_underscore = false;
            first.is_ascii_lowercase()
                && input.len() <= 64
                && !input.ends_with('_')
                && bytes.all(|byte| {
                    let is_underscore = byte == b'_';
                    let ok = (byte.is_ascii_lowercase() || byte.is_ascii_digit() || is_underscore)
                        && !(prev_underscore && is_underscore);
                    prev_underscore = is_underscore;
                    ok
                })
        });
        let forbidden = RUST_KEYWORDS.contains(&input)
            || RESERVED_MODULE_NAMES.contains(&input)
            || input.ends_with("_driver")
            || input.ends_with("_io")
            || input.ends_with("_native");
        if !valid_chars || forbidden {
            let error = ScaffoldError::InvalidPluginName(request.name.clone());
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        }
        let target_dir = if request.dir.file_name().and_then(|part| part.to_str()) == Some("src") {
            request.dir.clone()
        } else {
            request.dir.join("src")
        };
        let module_path = target_dir.join(format!("{input}.rs"));
        if module_path.exists() || module_path.symlink_metadata().is_ok() {
            let error = ScaffoldError::TargetAlreadyExists(module_path);
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        }
        let tests_path = target_dir.join(input).join("tests.rs");
        if tests_path.exists() || tests_path.symlink_metadata().is_ok() {
            let error = ScaffoldError::TargetAlreadyExists(tests_path);
            let message = error.to_string();
            commands
                .entity(entity)
                .insert((ScaffoldFailure(error), CliOutcome(Err(message))));
            continue;
        }
        let mut pascal = String::with_capacity(input.len());
        for segment in input.split('_').filter(|part| !part.is_empty()) {
            let mut chars = segment.chars();
            if let Some(first) = chars.next() {
                pascal.push(first.to_ascii_uppercase());
                pascal.push_str(chars.as_str());
            }
        }
        let files = vec![
            GeneratedFile {
                relative: PathBuf::from(format!("{input}.rs")),
                contents: PLUGIN_MODULE_TEMPLATE.replace("__PASCAL__", &pascal),
            },
            GeneratedFile {
                relative: PathBuf::from(format!("{input}/tests.rs")),
                contents: PLUGIN_TESTS_TEMPLATE.replace("__PASCAL__", &pascal),
            },
        ];
        commands.spawn((
            ScaffoldTarget,
            ChildOf(entity),
            TargetKind::Plugin,
            TargetName(request.name.clone()),
            TargetDir(target_dir),
            GeneratedFiles(files),
            WorkspaceMemberHint(None),
        ));
        commands.entity(entity).insert(ScaffoldPlanned);
    }
}
