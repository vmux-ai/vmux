use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;
use crate::frontend::{FrontendBuildPlan, FrontendPlanner};
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::native::Native;
use crate::native::tailwind::NativeTailwind;
use crate::platform::Host;
use crate::project_config::DxProjectConfig;
use crate::project_kind::{PackagerConfigPresent, ProjectKind};
use crate::repository::Checkout;
use crate::tailwind::TailwindPlan;
use crate::ts_codegen::TsRustSync;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundlePlatform {
    Desktop,
    Web,
    Macos,
    Linux,
    Windows,
    Ios,
    Tui,
    Service,
}

impl Default for BundlePlatform {
    fn default() -> Self {
        match Host::BUNDLE_DEFAULT_LABEL {
            "macos" => Self::Macos,
            "linux" => Self::Linux,
            "windows" => Self::Windows,
            _ => Self::Desktop,
        }
    }
}

impl fmt::Display for BundlePlatform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Desktop => "desktop",
            Self::Web => "web",
            Self::Macos => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Ios => "ios",
            Self::Tui => "tui",
            Self::Service => "service",
        };
        formatter.write_str(label)
    }
}

impl TryFrom<&str> for BundlePlatform {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(value: &str) -> Result<Self> {
        match value {
            "desktop" => Ok(Self::Desktop),
            "web" => Ok(Self::Web),
            "macos" => Ok(Self::Macos),
            "linux" => Ok(Self::Linux),
            "windows" => Ok(Self::Windows),
            "ios" => Ok(Self::Ios),
            "tui" => Ok(Self::Tui),
            "service" => Ok(Self::Service),
            other => Err(format!(
                "Unknown bundle platform '{other}'; expected one of: desktop, web, macos, linux, windows, ios, tui, service"
            )
            .into()),
        }
    }
}

struct WorkspacePackage(String);

impl TryFrom<(BundlePlatform, &DxProjectConfig)> for WorkspacePackage {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((platform, config): (BundlePlatform, &DxProjectConfig)) -> Result<Self> {
        let package = match platform {
            BundlePlatform::Web => config
                .targets
                .web
                .as_ref()
                .and_then(|target| target.package.as_deref()),
            BundlePlatform::Ios => config
                .targets
                .mobile
                .as_ref()
                .map(|target| target.package.as_str()),
            BundlePlatform::Tui => config
                .targets
                .tui
                .as_ref()
                .and_then(|target| target.package.as_deref()),
            BundlePlatform::Service => config
                .targets
                .service
                .as_ref()
                .and_then(|target| target.package.as_deref()),
            BundlePlatform::Desktop
            | BundlePlatform::Macos
            | BundlePlatform::Linux
            | BundlePlatform::Windows => config
                .targets
                .desktop
                .as_ref()
                .map(|target| target.package.as_str()),
        };
        package
            .filter(|name| !name.is_empty())
            .map(|name| Self(name.to_owned()))
            .ok_or_else(|| {
                format!("Missing target package for bundle platform '{platform}' in vmux.toml")
                    .into()
            })
    }
}

struct PackagerArgs(Vec<OsString>);

impl From<(BundlePlatform, bool)> for PackagerArgs {
    fn from((platform, release): (BundlePlatform, bool)) -> Self {
        let mut args = vec![OsString::from("packager")];
        if release {
            args.push(OsString::from("--release"));
        }
        let format = match platform {
            BundlePlatform::Macos => Some("app"),
            BundlePlatform::Linux => Some("appimage"),
            BundlePlatform::Windows => Some("nsis"),
            BundlePlatform::Desktop
            | BundlePlatform::Web
            | BundlePlatform::Ios
            | BundlePlatform::Tui
            | BundlePlatform::Service => None,
        };
        if let Some(format) = format {
            args.push(OsString::from("--formats"));
            args.push(OsString::from(format));
        }
        Self(args)
    }
}

struct ExternalCargoArgs(Vec<OsString>);

impl From<(Option<&str>, Option<&str>, bool)> for ExternalCargoArgs {
    fn from((bin, feature, release): (Option<&str>, Option<&str>, bool)) -> Self {
        let mut args = vec![OsString::from("build")];
        if release {
            args.push(OsString::from("--release"));
        }
        if let Some(bin) = bin {
            args.push(OsString::from("--bin"));
            args.push(OsString::from(bin));
        }
        if let Some(feature) = feature {
            args.push(OsString::from("--features"));
            args.push(OsString::from(feature));
        }
        Self(args)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundlePlan {
    pub project: ProjectKind,
    pub platform: BundlePlatform,
    pub release: bool,
    pub work_dir: PathBuf,
    pub tailwind: Option<TailwindPlan>,
    pub frontend: Option<FrontendBuildPlan>,
    pub cargo_args: Vec<OsString>,
    pub packager_args: Option<Vec<OsString>>,
    pub summary_binary_name: String,
}

impl TryFrom<(&Path, Option<BundlePlatform>, bool)> for BundlePlan {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((dir, platform, release): (&Path, Option<BundlePlatform>, bool)) -> Result<Self> {
        let project = ProjectKind::try_from(dir)?;
        let work_dir = project.as_ref().to_path_buf();
        let platform = platform.unwrap_or_default();
        let (tailwind, frontend, cargo_args, summary_binary_name) = match &project {
            ProjectKind::VmuxMonorepo { root } => {
                let config = DxProjectConfig::try_from(root)?;
                let tailwind_scope = match platform {
                    BundlePlatform::Web => "web",
                    BundlePlatform::Ios => "ios",
                    BundlePlatform::Tui | BundlePlatform::Service => "service",
                    BundlePlatform::Desktop
                    | BundlePlatform::Macos
                    | BundlePlatform::Linux
                    | BundlePlatform::Windows => "desktop",
                };
                let tailwind = TailwindPlan::try_from((root.as_path(), tailwind_scope, true)).ok();
                let frontend = config
                    .targets
                    .frontend
                    .as_ref()
                    .map(|fe| FrontendBuildPlan::try_from(&FrontendPlanner { root, config: fe }))
                    .transpose()?;
                let package = WorkspacePackage::try_from((platform, &config))?.0;
                let mut args = vec![OsString::from("build")];
                if release {
                    args.push(OsString::from("--release"));
                }
                args.extend(["-p".into(), OsString::from(&package)]);
                (tailwind, frontend, args, package)
            }
            ProjectKind::ExternalVmuxApp {
                root, package, bin, ..
            } => {
                let frontend = DxProjectConfig::try_from(root)
                    .ok()
                    .and_then(|config| config.targets.frontend)
                    .map(|fe| FrontendBuildPlan::try_from(&FrontendPlanner { root, config: &fe }))
                    .transpose()?;
                let tailwind = TailwindPlan::try_from((root.as_path(), true)).ok();
                let declared = Vec::<String>::from(&project);
                let candidates: &[&str] = match platform {
                    BundlePlatform::Desktop
                    | BundlePlatform::Macos
                    | BundlePlatform::Linux
                    | BundlePlatform::Windows => &["desktop", "window"],
                    BundlePlatform::Web => &["web"],
                    BundlePlatform::Ios => &["mobile", "ios"],
                    BundlePlatform::Tui => &["tui"],
                    BundlePlatform::Service => &["service", "service-daemon"],
                };
                let feature = candidates
                    .iter()
                    .copied()
                    .find(|candidate| declared.iter().any(|item| item == candidate));
                let args = ExternalCargoArgs::from((bin.as_deref(), feature, release)).0;
                let name = bin.clone().unwrap_or_else(|| package.clone());
                (tailwind, frontend, args, name)
            }
        };
        let packager_args = PackagerConfigPresent::from(project.as_ref())
            .0
            .then(|| PackagerArgs::from((platform, release)).0);
        Ok(Self {
            project,
            platform,
            release,
            work_dir,
            tailwind,
            frontend,
            cargo_args,
            packager_args,
            summary_binary_name,
        })
    }
}

pub struct BundleExecution;

impl TryFrom<(&BundlePlan, &Checkout, Environment)> for BundleExecution {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (plan, checkout, environment): (&BundlePlan, &Checkout, Environment),
    ) -> Result<Self> {
        let native = Native::from((checkout, environment));
        if let Some(frontend) = &plan.frontend {
            if let Some(codegen) = &frontend.codegen
                && ReadSymlinkMetadata::try_from(codegen.src.clone()).is_ok()
            {
                usize::try_from(&TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                })?;
            }
            if let Some((program, args)) = frontend.build_command.split_first() {
                let mut fe_build = Command::from(CommandSpec(
                    &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                    program,
                    &frontend.dir,
                ));
                fe_build.args(args);
                <()>::try_from(Execution::from(fe_build))?;
            }
            if ReadSymlinkMetadata::try_from(frontend.dist.clone()).is_err() {
                return Err(format!(
                    "Frontend build did not produce expected dist path '{}'",
                    frontend.dist.display()
                )
                .into());
            }
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(
                    ("VMUX_FRONTEND_DIST").into(),
                    (frontend.dist.as_os_str()).into(),
                );
        }

        if let Some(tailwind) = &plan.tailwind {
            NativeTailwind::try_from((&native, tailwind))?;
        }

        let cargo = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "CARGO_BIN",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("cargo"));
        let mut build: Command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            &cargo,
            &plan.work_dir,
        ));
        build.args(&plan.cargo_args);
        <()>::try_from(Execution::from(build))?;

        if let Some(packager_args) = &plan.packager_args {
            let mut packager: Command = Command::from(CommandSpec(
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                &cargo,
                &plan.work_dir,
            ));
            packager.args(packager_args);
            <()>::try_from(Execution::from(packager))?;
        }

        let profile = if plan.release { "release" } else { "debug" };
        let mut stdout = io::stdout().lock();
        writeln!(
            stdout,
            "Bundled {} ({}, {})",
            plan.summary_binary_name, plan.platform, profile
        )?;
        if let Some(tailwind) = &plan.tailwind {
            writeln!(stdout, "Stylesheet: {}", tailwind.target.output.display())?;
        }
        if let Some(frontend) = &plan.frontend {
            writeln!(stdout, "Frontend dist: {}", frontend.dist.display())?;
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn resolves_external_bundle_with_minified_tailwind_and_optional_packager() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "my_desktop_app"
version = "0.1.0"
edition = "2024"

[dependencies]
vmux_sdk = { version = "0.0.35", features = ["window"] }
"#,
        )
        .unwrap();
        fs::write(
            root.join("assets/tailwind.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();

        let standalone =
            BundlePlan::try_from((root.as_path(), Some(BundlePlatform::Macos), true)).unwrap();
        assert_eq!(standalone.platform, BundlePlatform::Macos);
        assert!(standalone.release);
        assert_eq!(standalone.summary_binary_name, "my_desktop_app");
        assert_eq!(
            standalone.cargo_args,
            vec![OsString::from("build"), "--release".into()]
        );
        assert!(standalone.packager_args.is_none());
        let tailwind = standalone.tailwind.expect("tailwind plan");
        assert!(tailwind.minify);
        assert!(Vec::<OsString>::from(&tailwind).contains(&OsString::from("--minify")));

        fs::write(root.join("Packager.toml"), "productName = \"MyApp\"\n").unwrap();
        let packaged =
            BundlePlan::try_from((root.as_path(), Some(BundlePlatform::Macos), true)).unwrap();
        assert_eq!(
            packaged.packager_args.unwrap(),
            vec![
                OsString::from("packager"),
                "--release".into(),
                "--formats".into(),
                "app".into(),
            ]
        );
    }

    #[test]
    fn resolves_debug_bundle_without_release_flag_while_keeping_tailwind_minified() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("web_app");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "web_app"
version = "0.1.0"

[features]
web = []

[dependencies]
vmux_sdk = { version = "0.0.35", features = ["ui"] }
"#,
        )
        .unwrap();
        fs::write(
            root.join("assets/tailwind.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();

        let plan =
            BundlePlan::try_from((root.as_path(), Some(BundlePlatform::Web), false)).unwrap();
        assert!(!plan.release);
        assert_eq!(
            plan.cargo_args,
            vec![OsString::from("build"), "--features".into(), "web".into()]
        );
        assert!(plan.tailwind.unwrap().minify);
    }

    #[test]
    fn resolves_service_and_tui_release_bundles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("svc_app");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "todo_service"
version = "0.1.0"

[features]
service = []
tui = []

[dependencies]
vmux_sdk = { version = "0.0.35" }
"#,
        )
        .unwrap();

        let service =
            BundlePlan::try_from((root.as_path(), Some(BundlePlatform::Service), true)).unwrap();
        assert_eq!(service.platform, BundlePlatform::Service);
        assert!(service.release);
        assert_eq!(
            service.cargo_args,
            vec![
                OsString::from("build"),
                "--release".into(),
                "--features".into(),
                "service".into(),
            ]
        );
        assert!(service.packager_args.is_none());

        let tui = BundlePlan::try_from((root.as_path(), Some(BundlePlatform::Tui), true)).unwrap();
        assert_eq!(tui.platform, BundlePlatform::Tui);
        assert_eq!(
            tui.cargo_args,
            vec![
                OsString::from("build"),
                "--release".into(),
                "--features".into(),
                "tui".into(),
            ]
        );
    }

    #[test]
    fn resolves_configured_frontend_build_plan_for_external_app() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"my_host\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nvmux_sdk = { version = \"0.0.35\", features = [\"http\"] }\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("vmux.toml"),
            "[project]\nname = \"my_host\"\n\n[targets.frontend]\ndir = \"web\"\nbuild = \"pnpm build\"\ndist = \"web/dist\"\n",
        )
        .unwrap();

        let canonical = root.canonicalize().unwrap();
        let bundle = BundlePlan::try_from((root, Some(BundlePlatform::Service), true)).unwrap();
        let fe_bundle = bundle.frontend.expect("frontend bundle plan");
        assert_eq!(fe_bundle.dir, canonical.join("web"));
        assert_eq!(
            fe_bundle.build_command,
            vec![OsString::from("pnpm"), OsString::from("build")]
        );
        assert_eq!(fe_bundle.dist, canonical.join("web/dist"));
    }
}
