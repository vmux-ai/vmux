pub use crate::new::{
    AppProfile, AppScaffoldError, AppScaffoldFailure, AppScaffoldOutcome, AppScaffoldSpec,
    PlannedAppFiles, ScaffoldPlugin, ScaffoldResult, ScaffoldedFile,
};

use std::path::{Path, PathBuf};

use vmux_ecs::cli::CliInvocation;

use crate::Result;
use crate::fs_jobs::{CreateDirAll, ReadDir, ReadSymlinkMetadata};
use crate::scaffold_react_vite::{REACT_VITE_MAIN, ReactViteTemplate};

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const DESKTOP_MAIN: &str = r#"use bevy_ecs::prelude::*;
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
            HomePlugin,
        ))
        .run();
}

static HOME_PAGE: Page = Page::pane("app://home/", HomeView)
    .titled("__NAME__")
    .with_permissions(&[HomeUiState::PERMISSION]);

struct HomePlugin;

impl Plugin for HomePlugin {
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
        main { class: "min-h-screen bg-zinc-950 text-zinc-100 flex items-center justify-center p-6",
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
        writer.push(page, HomeUiState { title: "__NAME__".into() });
    }
}

#[ui_state(Default, Eq)]
struct HomeUiState {
    title: String,
}

#[ui_event(Eq)]
struct HomeEvent {}
"#;

const WEB_MAIN: &str = r#"use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_sdk::http::Method;
use vmux_sdk::prelude::*;

fn main() {
    let addr: SocketAddr = "127.0.0.1:3030".parse().unwrap();
    App::new()
        .add_plugins((
            ServerPlugins,
            WebPlugin::bind(addr).title("__NAME__"),
            WebAppPlugin,
        ))
        .run();
}

struct WebAppPlugin;

impl Plugin for WebAppPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(handle_request);
    }
}

fn handle_request(
    trigger: On<WebRequest>,
    config: Single<&WebConfig>,
    mut responders: Query<&mut Responder>,
) {
    let req = trigger.event();
    if req.method == Method::GET
        && req.path == "/"
        && let Ok(mut responder) = responders.get_mut(req.entity)
        && let Some(tx) = responder.tx.take()
    {
        let doc = WebDocument::from((*config, rsx! { HomePage {} }));
        let _ = tx.send(Response::from(doc));
    }
}

#[component]
fn HomePage() -> Element {
    rsx! {
        main { class: "min-h-screen bg-zinc-950 text-zinc-100 flex items-center justify-center p-6",
            h1 { class: "text-2xl font-semibold tracking-tight", "__NAME__" }
        }
    }
}
"#;

const TUI_MAIN: &str = r#"use bevy_ecs::prelude::*;
use vmux_sdk::prelude::*;

fn main() {
    App::new()
        .add_plugins((MinimalPlugins, TuiAppPlugin))
        .run();
}

struct TuiAppPlugin;

impl Plugin for TuiAppPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, start);
    }
}

fn start() {
    println!("__NAME__ TUI ready");
}
"#;

const MOBILE_MAIN: &str = r#"use bevy_ecs::prelude::*;
use dioxus::prelude::{component, *};
use vmux_sdk::prelude::*;

fn main() {
    App::new()
        .add_plugins((
            MobilePlugins.set(MobilePlugin::titled("__NAME__").page(&HOME_PAGE)),
            HomePlugin,
        ))
        .run();
}

static HOME_PAGE: Page = Page::pane("app://home/", HomeView)
    .titled("__NAME__")
    .with_permissions(&[HomeUiState::PERMISSION]);

struct HomePlugin;

impl Plugin for HomePlugin {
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
        main { class: "min-h-screen bg-zinc-950 text-zinc-100 flex items-center justify-center p-6",
            h1 { class: "text-xl font-semibold tracking-tight", "{title}" }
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
        writer.push(page, HomeUiState { title: "__NAME__".into() });
    }
}

#[ui_state(Default, Eq)]
struct HomeUiState {
    title: String,
}

#[ui_event(Eq)]
struct HomeEvent {}
"#;

const SERVICE_MAIN: &str = r#"use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use vmux_sdk::http::Server;
use vmux_sdk::prelude::*;

fn main() {
    let addr: SocketAddr = "127.0.0.1:4040".parse().unwrap();
    App::new()
        .add_plugins((ServerPlugins, ServiceAppPlugin { addr }))
        .run();
}

struct ServiceAppPlugin {
    addr: SocketAddr,
}

impl Plugin for ServiceAppPlugin {
    fn build(&self, app: &mut App) {
        let addr = self.addr;
        app.add_systems(Startup, move |mut commands: Commands| {
            commands.spawn(Server::bind(addr));
            println!("__NAME__ service bound on http://{addr}");
        });
    }
}
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaffoldTemplate {
    Desktop,
    Web,
    Tui,
    Mobile,
    Service,
    ReactVite,
}

impl ScaffoldTemplate {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "desktop" => Ok(Self::Desktop),
            "web" => Ok(Self::Web),
            "tui" => Ok(Self::Tui),
            "mobile" => Ok(Self::Mobile),
            "service" => Ok(Self::Service),
            "react-vite" => Ok(Self::ReactVite),
            other => Err(format!(
                "Unknown template '{other}'; expected one of: desktop, web, tui, mobile, service, react-vite"
            )
            .into()),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Web => "web",
            Self::Tui => "tui",
            Self::Mobile => "mobile",
            Self::Service => "service",
            Self::ReactVite => "react-vite",
        }
    }

    pub fn has_ui(self) -> bool {
        matches!(self, Self::Desktop | Self::Web | Self::Mobile)
    }

    fn cargo_toml(self, name: &str) -> String {
        let version = env!("CARGO_PKG_VERSION");
        let ui_deps = "dioxus = \"0.7.9\"\n";
        let (features, extra) = match self {
            Self::Desktop => ("\"desktop\"", ui_deps),
            Self::Web => ("\"web\"", ui_deps),
            Self::Tui => ("\"tui\"", ""),
            Self::Mobile => ("\"mobile\"", ui_deps),
            Self::Service => ("\"server\"", ""),
            Self::ReactVite => ("\"http\"", ""),
        };
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nbevy_ecs = \"0.20\"\n{extra}vmux_sdk = {{ version = \"{version}\", features = [{features}] }}\n"
        )
    }

    fn vmux_toml(self, name: &str) -> String {
        let target_section = match self {
            Self::Desktop => {
                format!("[targets.desktop]\npackage = \"{name}\"\nbin = \"{name}\"\n")
            }
            Self::Web => format!("[targets.web]\npackage = \"{name}\"\n"),
            Self::Tui => format!("[targets.tui]\npackage = \"{name}\"\nbin = \"{name}\"\n"),
            Self::Mobile => format!("[targets.mobile]\npackage = \"{name}\"\nbin = \"{name}\"\n"),
            Self::Service => {
                format!("[targets.service]\npackage = \"{name}\"\nbin = \"{name}\"\n")
            }
            Self::ReactVite => {
                format!(
                    "[targets.service]\npackage = \"{name}\"\nbin = \"{name}\"\n\n[targets.frontend]\ndir = \"web\"\ndev = \"npm run dev\"\nbuild = \"npm run build\"\ndist = \"web/dist\"\nurl = \"http://127.0.0.1:5173\"\ncodegen_out = \"web/src/contracts.ts\"\n"
                )
            }
        };
        let assets = if self.has_ui() {
            "\n[[assets.tailwind]]\ndir = \".\"\ninput = \"assets/tailwind.css\"\noutput = \"assets/tailwind.out.css\"\n"
        } else {
            ""
        };
        format!("[project]\nname = \"{name}\"\nkind = \"app\"\n\n{target_section}{assets}")
    }

    fn main_rs(self, name: &str) -> String {
        let template = match self {
            Self::Desktop => DESKTOP_MAIN,
            Self::Web => WEB_MAIN,
            Self::Tui => TUI_MAIN,
            Self::Mobile => MOBILE_MAIN,
            Self::Service => SERVICE_MAIN,
            Self::ReactVite => REACT_VITE_MAIN,
        };
        template.replace("__NAME__", name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldFile {
    pub relative: PathBuf,
    pub contents: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldPlan {
    pub name: String,
    pub root: PathBuf,
    pub template: ScaffoldTemplate,
    pub files: Vec<ScaffoldFile>,
}

impl ScaffoldPlan {
    pub fn build(parent: &Path, name: &str, template: ScaffoldTemplate) -> Result<Self> {
        let root = parent.join(name);
        ScaffoldValidator(&root).validate(name)?;

        let mut files = vec![
            ScaffoldFile {
                relative: PathBuf::from("Cargo.toml"),
                contents: template.cargo_toml(name),
            },
            ScaffoldFile {
                relative: PathBuf::from("vmux.toml"),
                contents: template.vmux_toml(name),
            },
            ScaffoldFile {
                relative: PathBuf::from("src/main.rs"),
                contents: template.main_rs(name),
            },
            ScaffoldFile {
                relative: PathBuf::from(".gitignore"),
                contents: if template.has_ui() {
                    "/target\nassets/tailwind.out.css\n".into()
                } else {
                    "/target\n".into()
                },
            },
        ];
        if template.has_ui() {
            files.push(ScaffoldFile {
                relative: PathBuf::from("assets/tailwind.css"),
                contents: "@import \"tailwindcss\";\n".into(),
            });
        }
        if template == ScaffoldTemplate::ReactVite {
            files.extend(
                ReactViteTemplate {
                    name,
                    version: env!("CARGO_PKG_VERSION"),
                }
                .extra_files(),
            );
        }
        Ok(Self {
            name: name.to_owned(),
            root,
            template,
            files,
        })
    }

    pub fn write(&self) -> Result<()> {
        ScaffoldValidator(&self.root).validate_target()?;
        CreateDirAll::try_from(self.root.clone())?;
        for file in &self.files {
            let destination = self.root.join(&file.relative);
            if let Some(parent) = destination.parent() {
                CreateDirAll::try_from(parent.to_path_buf())?;
            }
            vmux_path::AtomicFile::write(&destination, file.contents.as_bytes())?;
        }
        Ok(())
    }

    pub fn execute_invocation(invocation: &CliInvocation) -> Result<()> {
        let name = vmux_ecs::cli::CliArgValue::from((invocation, "name"))
            .0
            .ok_or("Missing project name; usage: vmux new <name>")?;
        let template = ScaffoldTemplate::parse(
            vmux_ecs::cli::CliArgValue::from((invocation, "template"))
                .0
                .unwrap_or("desktop"),
        )?;
        let parent = vmux_ecs::cli::CliArgOsValue::from((invocation, "path"))
            .0
            .map(PathBuf::from)
            .map_or_else(std::env::current_dir, Ok)?;
        let plan = Self::build(&parent, name, template)?;
        plan.write()?;
        println!(
            "Created {} Vmux Framework app '{}' at {}",
            plan.template.label(),
            plan.name,
            plan.root.display()
        );
        Ok(())
    }
}

struct ScaffoldValidator<'a>(&'a Path);

impl ScaffoldValidator<'_> {
    fn validate(&self, name: &str) -> Result<()> {
        Self::validate_name(name)?;
        self.validate_target()
    }

    fn validate_name(name: &str) -> Result<()> {
        let mut bytes = name.bytes();
        let Some(first) = bytes.next() else {
            return Err("Invalid crate name '': name must not be empty".into());
        };
        if name.len() > 64
            || !first.is_ascii_alphabetic()
            || !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(format!("Invalid crate name '{name}': use ASCII letters, digits, '-' or '_', starting with a letter").into());
        }
        if RUST_KEYWORDS.contains(&name) {
            return Err(format!("Invalid crate name '{name}': Rust keyword is reserved").into());
        }
        Ok(())
    }

    fn validate_target(&self) -> Result<()> {
        let Ok(ReadSymlinkMetadata(metadata)) = ReadSymlinkMetadata::try_from(self.0.to_path_buf())
        else {
            return Ok(());
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(format!(
                "Target path '{}' already exists and is not an empty directory",
                self.0.display()
            )
            .into());
        }
        if !ReadDir::try_from(self.0.to_path_buf())?.0.is_empty() {
            return Err(format!(
                "Target directory '{}' already exists and is not empty",
                self.0.display()
            )
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn builds_and_writes_all_five_templates_with_expected_files() {
        let dir = tempfile::tempdir().unwrap();
        for (template, expect_tailwind) in [
            (ScaffoldTemplate::Desktop, true),
            (ScaffoldTemplate::Web, true),
            (ScaffoldTemplate::Tui, false),
            (ScaffoldTemplate::Mobile, true),
            (ScaffoldTemplate::Service, false),
        ] {
            let name = format!("demo_{}", template.label());
            let plan = ScaffoldPlan::build(dir.path(), &name, template).unwrap();
            plan.write().unwrap();

            let cargo = fs::read_to_string(plan.root.join("Cargo.toml")).unwrap();
            assert!(cargo.contains(&format!("name = \"{name}\"")), "{cargo}");
            assert!(cargo.contains("bevy_ecs = \"0.20\""), "{cargo}");
            assert!(cargo.contains("vmux_sdk"), "{cargo}");

            let main_rs = fs::read_to_string(plan.root.join("src/main.rs")).unwrap();
            let main_pos = main_rs.find("fn main()").expect("fn main present");
            if let Some(plugin_pos) = main_rs.find("impl Plugin for") {
                assert!(main_pos < plugin_pos, "fn main must come first");
            }
            assert!(
                !main_rs
                    .lines()
                    .any(|line| line.trim_start().starts_with("//")),
                "generated code has no comments"
            );

            if template == ScaffoldTemplate::Web {
                assert!(cargo.contains("features = [\"web\"]"), "{cargo}");
                assert!(cargo.contains("dioxus = \"0.7.9\""), "{cargo}");
                assert!(!cargo.contains("rkyv"), "{cargo}");
                assert!(!cargo.contains("serde"), "{cargo}");
                assert!(main_rs.contains("WebPlugin::bind(addr)"), "{main_rs}");
                assert!(main_rs.contains("On<WebRequest>"), "{main_rs}");
                assert!(
                    main_rs.contains("WebDocument::from((*config, rsx! { HomePage {} }))"),
                    "{main_rs}"
                );
            }

            let tailwind_path = plan.root.join("assets/tailwind.css");
            assert_eq!(tailwind_path.is_file(), expect_tailwind);
            if expect_tailwind {
                assert_eq!(
                    fs::read_to_string(&tailwind_path).unwrap(),
                    "@import \"tailwindcss\";\n"
                );
            }
            assert!(plan.root.join("vmux.toml").is_file());
            let parsed_config = crate::project_config::DxProjectConfig::load(&plan.root).unwrap();
            assert_eq!(parsed_config.project.name, name);
            assert!(
                !(parsed_config.project.kind
                    == crate::project_config::ProjectConfigKind::Workspace)
            );
            assert!(
                parsed_config
                    .packaging
                    .as_ref()
                    .and_then(|pkg| pkg.cef.as_ref())
                    .is_none()
            );
            assert!(plan.root.join(".gitignore").is_file());
        }
    }

    #[test]
    fn rejects_invalid_crate_names() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "",
            "123app",
            "-bad",
            "bad/name",
            "bad space",
            "fn",
            "struct",
        ] {
            assert!(
                ScaffoldPlan::build(dir.path(), bad, ScaffoldTemplate::Desktop).is_err(),
                "expected invalid name '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn rejects_non_empty_existing_directory_and_allows_empty_directory() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("occupied");
        fs::create_dir_all(&existing).unwrap();
        fs::write(existing.join("README.md"), "existing\n").unwrap();
        let error = ScaffoldPlan::build(dir.path(), "occupied", ScaffoldTemplate::Desktop)
            .unwrap_err()
            .to_string();
        assert!(error.contains("not empty"), "{error}");

        let empty = dir.path().join("empty_app");
        fs::create_dir_all(&empty).unwrap();
        let plan = ScaffoldPlan::build(dir.path(), "empty_app", ScaffoldTemplate::Tui).unwrap();
        plan.write().unwrap();
        assert!(empty.join("Cargo.toml").is_file());
    }

    #[test]
    fn react_vite_template_scaffolds_rust_host_and_dumb_react_frontend() {
        let dir = tempfile::tempdir().unwrap();
        let plan =
            ScaffoldPlan::build(dir.path(), "demo_react", ScaffoldTemplate::ReactVite).unwrap();
        plan.write().unwrap();
        assert!(plan.root.join("Cargo.toml").is_file());
        assert!(plan.root.join("src/main.rs").is_file());
        assert!(plan.root.join("web/package.json").is_file());
        assert!(plan.root.join("web/src/App.tsx").is_file());
        let app_tsx = fs::read_to_string(plan.root.join("web/src/App.tsx")).unwrap();
        assert!(app_tsx.contains("useUiState"));
        assert!(app_tsx.contains("useSendUiEvent"));
        assert!(!app_tsx.contains("__NAME__"));
        let main_tsx = fs::read_to_string(plan.root.join("web/src/main.tsx")).unwrap();
        assert!(main_tsx.contains("waitMs: 15000"));
        let pkg_json = fs::read_to_string(plan.root.join("web/package.json")).unwrap();
        assert!(pkg_json.contains("vmux dx codegen --from-rust"));
        let main_rs = fs::read_to_string(plan.root.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("WebPlugin::bind(addr)"));
    }

    #[test]
    fn all_scaffold_templates_parse_and_match_contract_wire_ids() {
        let dir = tempfile::tempdir().unwrap();
        for template in [
            ScaffoldTemplate::Desktop,
            ScaffoldTemplate::Web,
            ScaffoldTemplate::Tui,
            ScaffoldTemplate::Mobile,
            ScaffoldTemplate::Service,
            ScaffoldTemplate::ReactVite,
        ] {
            let name = format!("check_{}", template.label().replace('-', "_"));
            let plan = ScaffoldPlan::build(dir.path(), &name, template).unwrap();
            let main_rs = plan
                .files
                .iter()
                .find(|file| file.relative == Path::new("src/main.rs"))
                .expect("every template writes src/main.rs");
            assert!(
                syn::parse_file(&main_rs.contents).is_ok(),
                "template {} src/main.rs must parse as valid Rust",
                template.label()
            );
            assert!(
                !main_rs.contents.contains("On<Add,")
                    && !main_rs.contents.contains("On<Remove,")
                    && !main_rs.contents.contains("HttpBridgeConfig"),
                "template {} uses invalid legacy observer or removed bridge API",
                template.label()
            );
            if template == ScaffoldTemplate::ReactVite {
                let app_tsx = plan
                    .files
                    .iter()
                    .find(|file| file.relative == Path::new("web/src/App.tsx"))
                    .expect("react-vite template writes web/src/App.tsx");
                let contracts =
                    crate::ts_codegen_rust::RustContractScanner::parse_source(&main_rs.contents);
                assert!(
                    !contracts.is_empty(),
                    "react-vite template must declare UI contracts"
                );
                for contract in contracts {
                    assert!(
                        app_tsx
                            .contents
                            .contains(&format!("id: \"{}\"", contract.id)),
                        "web/src/App.tsx missing Rust contract wire id `{}`",
                        contract.id
                    );
                }
            }
        }
    }
}
