use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_path::AtomicFile;

use super::ScaffoldSet;
use crate::fs_jobs::{CreateDirAll, ReadDir, ReadSymlinkMetadata};

const RESERVED_CRATE_NAMES: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const DESKTOP_APP_MAIN: &str = r#"use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_sdk::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(
                DesktopPlugin::titled("__NAME__")
                    .size(960, 640)
                    .page(&HOME_PAGE),
            ),
            __PASCAL__Plugin,
        ))
        .run();
}

static HOME_PAGE: Page = Page::pane("app://home/", HomeView)
    .titled("__NAME__")
    .with_permissions(&[HomeUiState::PERMISSION]);

pub struct __PASCAL__Plugin;

impl Plugin for __PASCAL__Plugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<HomeUiState, HomeEvent>::default())
            .add_observer(attach_home);
    }
}

#[component]
fn HomeView() -> Element {
    let binding = use_ui_state::<HomeUiState>();
    let title = binding.state.read().title.clone();
    rsx! {
        main { class: "min-h-screen flex items-center justify-center p-6",
            h1 { class: "text-2xl font-semibold tracking-tight", "{title}" }
        }
    }
}

fn attach_home(
    trigger: On<Add<UiIpcReady>>,
    pages: Query<(), With<HostedPage>>,
    mut writer: UiStateWriter<HomeUiState>,
) {
    let page = trigger.event_target();
    if pages.contains(page) {
        writer.push(
            page,
            HomeUiState {
                title: "__NAME__".to_owned(),
            },
        );
    }
}

#[ui_state(Default, Eq)]
pub struct HomeUiState {
    pub title: String,
}

#[ui_event(Eq)]
pub struct HomeEvent {}
"#;

const WEB_APP_MAIN: &str = r#"use std::net::SocketAddr;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_sdk::http::Method;
use vmux_sdk::prelude::*;

fn main() {
    let addr = SocketAddr::from(([127, 0, 0, 1], 3030));
    App::new()
        .add_plugins((
            ServerPlugins,
            WebPlugin::bind(addr).title("__NAME__"),
            __PASCAL__Plugin,
        ))
        .run();
}

pub struct __PASCAL__Plugin;

impl Plugin for __PASCAL__Plugin {
    fn build(&self, app: &mut App) {
        app.add_observer(serve_request);
    }
}

fn serve_request(trigger: On<WebRequest>, mut web: WebResponder) {
    let req = trigger.event();
    if req.method == Method::GET && req.path == "/" {
        web.page(req.entity, rsx! { HomePage {} });
    }
}

#[component]
fn HomePage() -> Element {
    rsx! {
        main { class: "min-h-screen flex items-center justify-center p-6",
            h1 { class: "text-2xl font-semibold tracking-tight", "__NAME__" }
        }
    }
}
"#;

const TUI_APP_MAIN: &str = r#"use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_sdk::MinimalPlugins;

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
pub struct __PASCAL__Screen {
    pub title: String,
    pub rendered: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct __PASCAL__Started {
    pub entity: Entity,
}

fn seed(mut commands: Commands) {
    commands.spawn(__PASCAL__Screen {
        title: "__NAME__".to_owned(),
        rendered: false,
    });
}

fn advance(
    mut screens: Query<(Entity, &mut __PASCAL__Screen)>,
    mut started: MessageWriter<__PASCAL__Started>,
) {
    for (entity, mut screen) in &mut screens {
        if !screen.rendered {
            screen.rendered = true;
            println!("{} TUI ready", screen.title);
            started.write(__PASCAL__Started { entity });
        }
    }
}
"#;

const HEADLESS_APP_MAIN: &str = r#"use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_sdk::MinimalPlugins;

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

pub(super) struct AppSpecPlugin;

impl Plugin for AppSpecPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, write_spec.in_set(ScaffoldSet::Write));
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppProfile {
    #[default]
    Desktop,
    Web,
    Tui,
    Headless,
}

impl From<AppProfile> for &'static str {
    fn from(profile: AppProfile) -> Self {
        match profile {
            AppProfile::Desktop => "desktop",
            AppProfile::Web => "web",
            AppProfile::Tui => "tui",
            AppProfile::Headless => "headless",
        }
    }
}

impl TryFrom<&str> for AppProfile {
    type Error = AppScaffoldError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "desktop" => Ok(Self::Desktop),
            "web" => Ok(Self::Web),
            "tui" => Ok(Self::Tui),
            "headless" => Ok(Self::Headless),
            other => Err(AppScaffoldError::InvalidProfile(other.to_owned())),
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppScaffoldSpec {
    pub name: String,
    pub target_dir: PathBuf,
    pub profile: AppProfile,
    pub sdk_version: String,
    pub force: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaffoldedFile {
    pub relative_path: PathBuf,
    pub contents: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedAppFiles(pub Vec<ScaffoldedFile>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScaffoldResult {
    pub name: String,
    pub target_dir: PathBuf,
    pub profile: AppProfile,
    pub files: Vec<PathBuf>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AppScaffoldOutcome(pub ScaffoldResult);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct AppScaffoldFailure(pub AppScaffoldError);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppScaffoldError {
    InvalidName(String),
    ReservedName(String),
    InvalidProfile(String),
    TargetNotEmpty(PathBuf),
    TargetNotDirectory(PathBuf),
    Io { path: PathBuf, detail: String },
}

impl fmt::Display for AppScaffoldError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(name) => write!(
                formatter,
                "Invalid crate name `{name}`: must match ^[a-z][a-z0-9_]*$"
            ),
            Self::ReservedName(name) => {
                write!(
                    formatter,
                    "Invalid crate name `{name}`: reserved Rust keyword"
                )
            }
            Self::InvalidProfile(profile) => write!(
                formatter,
                "Unknown app profile `{profile}`: expected desktop, web, tui, or headless"
            ),
            Self::TargetNotEmpty(path) => write!(
                formatter,
                "Target directory `{}` already exists and is not empty (pass --force to overwrite)",
                path.display()
            ),
            Self::TargetNotDirectory(path) => write!(
                formatter,
                "Target path `{}` already exists and is not a directory",
                path.display()
            ),
            Self::Io { path, detail } => {
                write!(formatter, "Failed to write {}: {detail}", path.display())
            }
        }
    }
}

impl Error for AppScaffoldError {}

impl From<(&str, AppProfile, &str)> for PlannedAppFiles {
    fn from((name, profile, sdk_version): (&str, AppProfile, &str)) -> Self {
        let mut pascal = String::with_capacity(name.len());
        for segment in name.split(['_', '-']).filter(|part| !part.is_empty()) {
            let mut chars = segment.chars();
            if let Some(first) = chars.next() {
                pascal.push(first.to_ascii_uppercase());
                pascal.push_str(chars.as_str());
            }
        }
        let (sdk_feature, extra_deps, main_template) = match profile {
            AppProfile::Desktop => ("desktop", "dioxus = \"0.7.9\"\n", DESKTOP_APP_MAIN),
            AppProfile::Web => ("web", "dioxus = \"0.7.9\"\n", WEB_APP_MAIN),
            AppProfile::Tui => ("tui", "", TUI_APP_MAIN),
            AppProfile::Headless => ("ecs", "", HEADLESS_APP_MAIN),
        };
        let profile_label: &'static str = profile.into();
        let cargo_toml = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT OR Apache-2.0\"\n\n[dependencies]\nbevy_app = \"0.20\"\nbevy_ecs = \"0.20\"\n{extra_deps}vmux_sdk = {{ version = \"{sdk_version}\", features = [\"{sdk_feature}\"] }}\n"
        );
        let main_rs = main_template
            .replace("__PASCAL__", &pascal)
            .replace("__NAME__", name);
        let readme = format!(
            "# {name}\n\nMinimal Pure-ECS Vmux SDK application (`{profile_label}` profile).\n\n## Run\n\n```sh\ncargo run\n```\n"
        );
        let gitignore = "/target\n.vmux/\n".to_owned();
        Self(vec![
            ScaffoldedFile {
                relative_path: PathBuf::from("Cargo.toml"),
                contents: cargo_toml,
            },
            ScaffoldedFile {
                relative_path: PathBuf::from("src/main.rs"),
                contents: main_rs,
            },
            ScaffoldedFile {
                relative_path: PathBuf::from("README.md"),
                contents: readme,
            },
            ScaffoldedFile {
                relative_path: PathBuf::from(".gitignore"),
                contents: gitignore,
            },
        ])
    }
}

impl TryFrom<&AppScaffoldSpec> for PlannedAppFiles {
    type Error = AppScaffoldError;

    fn try_from(spec: &AppScaffoldSpec) -> Result<Self, Self::Error> {
        let name = spec.name.as_str();
        let mut bytes = name.bytes();
        let valid = bytes.next().is_some_and(|first| {
            first.is_ascii_lowercase()
                && name.len() <= 64
                && bytes
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        });
        if !valid {
            return Err(AppScaffoldError::InvalidName(spec.name.clone()));
        }
        if RESERVED_CRATE_NAMES.contains(&name) {
            return Err(AppScaffoldError::ReservedName(spec.name.clone()));
        }
        Ok(Self::from((name, spec.profile, spec.sdk_version.as_str())))
    }
}

impl TryFrom<&AppScaffoldSpec> for ScaffoldResult {
    type Error = AppScaffoldError;

    fn try_from(spec: &AppScaffoldSpec) -> Result<Self, Self::Error> {
        let planned = PlannedAppFiles::try_from(spec)?;
        let target: &Path = spec.target_dir.as_path();
        if let Ok(ReadSymlinkMetadata(metadata)) =
            ReadSymlinkMetadata::try_from(target.to_path_buf())
        {
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(AppScaffoldError::TargetNotDirectory(
                    spec.target_dir.clone(),
                ));
            }
            if !spec.force {
                let entries = ReadDir::try_from(target.to_path_buf()).map_err(|error| {
                    AppScaffoldError::Io {
                        path: spec.target_dir.clone(),
                        detail: error.to_string(),
                    }
                })?;
                if !entries.0.is_empty() {
                    return Err(AppScaffoldError::TargetNotEmpty(spec.target_dir.clone()));
                }
            }
        }
        CreateDirAll::try_from(target.to_path_buf()).map_err(|error| AppScaffoldError::Io {
            path: spec.target_dir.clone(),
            detail: error.to_string(),
        })?;
        let mut written = Vec::with_capacity(planned.0.len());
        for file in &planned.0 {
            let destination = target.join(&file.relative_path);
            if let Some(parent) = destination.parent() {
                CreateDirAll::try_from(parent.to_path_buf()).map_err(|error| {
                    AppScaffoldError::Io {
                        path: parent.to_path_buf(),
                        detail: error.to_string(),
                    }
                })?;
            }
            AtomicFile::write(&destination, file.contents.as_bytes()).map_err(|error| {
                AppScaffoldError::Io {
                    path: destination,
                    detail: error.to_string(),
                }
            })?;
            written.push(file.relative_path.clone());
        }
        Ok(Self {
            name: spec.name.clone(),
            target_dir: spec.target_dir.clone(),
            profile: spec.profile,
            files: written,
        })
    }
}

fn write_spec(
    specs: Query<
        (Entity, &AppScaffoldSpec),
        (Without<AppScaffoldOutcome>, Without<AppScaffoldFailure>),
    >,
    mut commands: Commands,
) {
    for (entity, spec) in &specs {
        match ScaffoldResult::try_from(spec) {
            Ok(result) => {
                commands.entity(entity).insert(AppScaffoldOutcome(result));
            }
            Err(error) => {
                commands.entity(entity).insert(AppScaffoldFailure(error));
            }
        }
    }
}
