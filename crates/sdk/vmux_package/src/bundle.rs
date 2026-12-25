use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_dx::environment::Environment;
use vmux_dx::execution::Execution;
use vmux_dx::frontend::{FrontendBuildPlan, FrontendPlanner};
use vmux_dx::fs_jobs::ReadSymlinkMetadata;
use vmux_dx::native::Native;
use vmux_dx::native::tailwind::NativeTailwind;
use vmux_dx::platform::Host;
use vmux_dx::project_config::DxProjectConfig;
use vmux_dx::project_kind::ProjectKind;
use vmux_dx::repository::Checkout;
use vmux_dx::tailwind::TailwindPlan;
use vmux_dx::ts_codegen::TsRustSync;

use crate::Result;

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

impl BundlePlatform {
    pub fn parse(value: &str) -> Result<Self> {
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

    pub fn host_default() -> Self {
        match Host::BUNDLE_DEFAULT_LABEL {
            "macos" => Self::Macos,
            "linux" => Self::Linux,
            "windows" => Self::Windows,
            _ => Self::Desktop,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Web => "web",
            Self::Macos => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Ios => "ios",
            Self::Tui => "tui",
            Self::Service => "service",
        }
    }

    pub fn packager_format(self) -> Option<&'static str> {
        match self {
            Self::Macos => Some("app"),
            Self::Linux => Some("appimage"),
            Self::Windows => Some("nsis"),
            Self::Desktop | Self::Web | Self::Ios | Self::Tui | Self::Service => None,
        }
    }

    fn feature_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Desktop | Self::Macos | Self::Linux | Self::Windows => &["desktop", "window"],
            Self::Web => &["web"],
            Self::Ios => &["mobile", "ios"],
            Self::Tui => &["tui"],
            Self::Service => &["service", "service-daemon"],
        }
    }

    fn tailwind_scope(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Ios => "ios",
            Self::Tui | Self::Service => "service",
            Self::Desktop | Self::Macos | Self::Linux | Self::Windows => "desktop",
        }
    }
}

struct BundleTarget(BundlePlatform);

impl BundleTarget {
    fn workspace_package(self, config: &DxProjectConfig) -> Result<String> {
        let package = match self.0 {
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
            .map(str::to_owned)
            .ok_or_else(|| {
                format!(
                    "Missing target package for bundle platform '{}' in vmux.toml",
                    self.0.label()
                )
                .into()
            })
    }

    fn packager_args(self, release: bool) -> Vec<OsString> {
        let mut args = vec![OsString::from("packager")];
        if release {
            args.push(OsString::from("--release"));
        }
        if let Some(format) = self.0.packager_format() {
            args.push(OsString::from("--formats"));
            args.push(OsString::from(format));
        }
        args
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

impl BundlePlan {
    pub fn resolve(dir: &Path, platform: Option<BundlePlatform>, release: bool) -> Result<Self> {
        let project = ProjectKind::detect(dir)?;
        let work_dir = project.root().to_path_buf();
        let platform = platform.unwrap_or_else(BundlePlatform::host_default);
        let (tailwind, frontend, cargo_args, summary_binary_name) = match &project {
            ProjectKind::VmuxMonorepo { root } => {
                let config = DxProjectConfig::load(root)?;
                let tailwind =
                    TailwindPlan::detect_workspace(root, platform.tailwind_scope(), true)
                        .into_iter()
                        .next();
                let frontend = config
                    .targets
                    .frontend
                    .as_ref()
                    .map(|fe| FrontendPlanner { root, config: fe }.build_plan())
                    .transpose()?;
                let package = BundleTarget(platform).workspace_package(&config)?;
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
                let frontend = DxProjectConfig::load(root)
                    .ok()
                    .and_then(|config| config.targets.frontend)
                    .map(|fe| FrontendPlanner { root, config: &fe }.build_plan())
                    .transpose()?;
                let tailwind = TailwindPlan::detect(root, true);
                let declared = project.declared_features();
                let feature = platform
                    .feature_candidates()
                    .iter()
                    .copied()
                    .find(|candidate| declared.iter().any(|item| item == candidate));
                let args = Self::external_cargo_args(bin.as_deref(), feature, release);
                let name = bin.clone().unwrap_or_else(|| package.clone());
                (tailwind, frontend, args, name)
            }
        };
        let packager_args = project
            .has_packager_config()
            .then(|| BundleTarget(platform).packager_args(release));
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

    pub fn execute(&self, checkout: &Checkout, environment: Environment) -> Result<()> {
        BundleRunner(Native::new(checkout, environment)).run(self)
    }

    fn external_cargo_args(
        bin: Option<&str>,
        feature: Option<&str>,
        release: bool,
    ) -> Vec<OsString> {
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
        args
    }
}

struct BundleRunner(Native);

impl BundleRunner {
    fn run(&self, plan: &BundlePlan) -> Result<()> {
        if let Some(frontend) = &plan.frontend {
            if let Some(codegen) = &frontend.codegen
                && ReadSymlinkMetadata::try_from(codegen.src.clone()).is_ok()
            {
                TsRustSync {
                    src: &codegen.src,
                    out: &codegen.out,
                }
                .write_if_changed()?;
            }
            if let Some((program, args)) = frontend.build_command.split_first() {
                let mut fe_build = self.0.env_command(program, &frontend.dir);
                fe_build.args(args);
                Execution::new(fe_build).run()?;
            }
            if ReadSymlinkMetadata::try_from(frontend.dist.clone()).is_err() {
                return Err(format!(
                    "Frontend build did not produce expected dist path '{}'",
                    frontend.dist.display()
                )
                .into());
            }
            self.0
                .env_set("VMUX_FRONTEND_DIST", frontend.dist.as_os_str());
        }

        if let Some(tailwind) = &plan.tailwind {
            let runner = NativeTailwind(self.0.clone());
            runner.prepare()?;
            runner.compile(tailwind)?;
        }

        let cargo = self.0.get("CARGO_BIN", "cargo");
        let mut build: Command = self.0.env_command(&cargo, &plan.work_dir);
        build.args(&plan.cargo_args);
        Execution::new(build).run()?;

        if let Some(packager_args) = &plan.packager_args {
            let mut packager: Command = self.0.env_command(&cargo, &plan.work_dir);
            packager.args(packager_args);
            Execution::new(packager).run()?;
        }

        let profile = if plan.release { "release" } else { "debug" };
        let mut stdout = io::stdout().lock();
        writeln!(
            stdout,
            "Bundled {} ({}, {})",
            plan.summary_binary_name,
            plan.platform.label(),
            profile
        )?;
        if let Some(tailwind) = &plan.tailwind {
            writeln!(stdout, "Stylesheet: {}", tailwind.target.output.display())?;
        }
        if let Some(frontend) = &plan.frontend {
            writeln!(stdout, "Frontend dist: {}", frontend.dist.display())?;
        }
        Ok(())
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

        let standalone = BundlePlan::resolve(&root, Some(BundlePlatform::Macos), true).unwrap();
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
        assert!(tailwind.args().contains(&OsString::from("--minify")));

        fs::write(root.join("Packager.toml"), "productName = \"MyApp\"\n").unwrap();
        let packaged = BundlePlan::resolve(&root, Some(BundlePlatform::Macos), true).unwrap();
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

        let plan = BundlePlan::resolve(&root, Some(BundlePlatform::Web), false).unwrap();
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

        let service = BundlePlan::resolve(&root, Some(BundlePlatform::Service), true).unwrap();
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

        let tui = BundlePlan::resolve(&root, Some(BundlePlatform::Tui), true).unwrap();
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
            "[package]\nname = \"my_host\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nvmux_sdk = { version = \"0.0.35\", features = [\"ui-bridge\"] }\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("vmux.toml"),
            "[project]\nname = \"my_host\"\n\n[targets.frontend]\ndir = \"web\"\nbuild = \"pnpm build\"\ndist = \"web/dist\"\n",
        )
        .unwrap();

        let canonical = root.canonicalize().unwrap();
        let bundle = BundlePlan::resolve(root, Some(BundlePlatform::Service), true).unwrap();
        let fe_bundle = bundle.frontend.expect("frontend bundle plan");
        assert_eq!(fe_bundle.dir, canonical.join("web"));
        assert_eq!(
            fe_bundle.build_command,
            vec![OsString::from("pnpm"), OsString::from("build")]
        );
        assert_eq!(fe_bundle.dist, canonical.join("web/dist"));
    }
}
