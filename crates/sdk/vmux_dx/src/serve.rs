use std::ffi::OsString;
use std::path::{Path, PathBuf};

use vmux_ecs::cli::CliInvocation;

use crate::Result;
use crate::environment::Environment;
use crate::frontend::{FrontendPlanner, FrontendServePlan};
use crate::native::Native;
use crate::native::serve::NativeServe;
use crate::project_config::DxProjectConfig;
use crate::project_kind::ProjectKind;
use crate::repository::Checkout;
use crate::tailwind::TailwindPlan;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServePlatform {
    Desktop,
    Web,
    Tui,
    Mobile,
    Service,
}

impl ServePlatform {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "desktop" => Ok(Self::Desktop),
            "web" => Ok(Self::Web),
            "tui" => Ok(Self::Tui),
            "mobile" => Ok(Self::Mobile),
            "service" => Ok(Self::Service),
            other => Err(format!(
                "Unknown serve platform '{other}'; expected one of: desktop, web, tui, mobile, service"
            )
            .into()),
        }
    }

    fn feature_candidates(self) -> &'static [&'static str] {
        match self {
            Self::Desktop => &["desktop", "window"],
            Self::Web => &["web"],
            Self::Tui => &["tui"],
            Self::Mobile => &["mobile"],
            Self::Service => &["service", "service-daemon"],
        }
    }

    fn tailwind_scope(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Web => "web",
            Self::Mobile => "ios",
            Self::Tui | Self::Service => "service",
        }
    }
}

struct DesktopServeArgs(Vec<OsString>);

impl TryFrom<(&DxProjectConfig, bool)> for DesktopServeArgs {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((config, release): (&DxProjectConfig, bool)) -> Result<Self> {
        let desktop = config
            .targets
            .desktop
            .as_ref()
            .ok_or("Missing [targets.desktop] in vmux.toml")?;
        let mut args = vec!["-p".into(), OsString::from(&desktop.package)];
        if release {
            if let Some(feature) = desktop
                .release_feature
                .as_deref()
                .filter(|feature| !feature.is_empty())
            {
                args.extend(["--features".into(), OsString::from(feature)]);
            }
        } else {
            if desktop.no_default_features_in_dev {
                args.push("--no-default-features".into());
            }
            if let Some(features) = desktop
                .dev_features
                .as_deref()
                .filter(|features| !features.is_empty())
            {
                args.extend(["--features".into(), OsString::from(features)]);
            }
        }
        Ok(Self(args))
    }
}

struct WebServeArgs(Vec<OsString>);

impl TryFrom<&DxProjectConfig> for WebServeArgs {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(config: &DxProjectConfig) -> Result<Self> {
        let web = config
            .targets
            .web
            .as_ref()
            .ok_or("Missing [targets.web] in vmux.toml")?;
        let pkg = web
            .serve_package
            .as_deref()
            .or(web.package.as_deref())
            .ok_or("Missing web serve package in vmux.toml")?;
        let mut args = vec!["-p".into(), OsString::from(pkg)];
        if let Some(example) = &web.serve_example {
            args.extend(["--example".into(), OsString::from(example)]);
        }
        if !web.serve_features.is_empty() {
            args.extend([
                "--features".into(),
                OsString::from(web.serve_features.join(",")),
            ]);
        }
        Ok(Self(args))
    }
}

struct TuiServeArgs(Vec<OsString>);

impl TryFrom<(&DxProjectConfig, &[OsString])> for TuiServeArgs {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((config, forward): (&DxProjectConfig, &[OsString])) -> Result<Self> {
        let tui = config
            .targets
            .tui
            .as_ref()
            .ok_or("Missing [targets.tui] in vmux.toml")?;
        let mut args = Vec::new();
        if let Some(pkg) = &tui.package {
            args.extend(["-p".into(), OsString::from(pkg)]);
        }
        if let Some(bin) = &tui.bin {
            args.extend(["--bin".into(), OsString::from(bin)]);
        }
        if !tui.args.is_empty() || !forward.is_empty() {
            args.push("--".into());
            args.extend(tui.args.iter().map(OsString::from));
            args.extend(forward.iter().cloned());
        }
        Ok(Self(args))
    }
}

struct ServiceServeArgs(Vec<OsString>);

impl TryFrom<&DxProjectConfig> for ServiceServeArgs {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(config: &DxProjectConfig) -> Result<Self> {
        let svc = config
            .targets
            .service
            .as_ref()
            .ok_or("Missing [targets.service] in vmux.toml")?;
        let mut args = Vec::new();
        if let Some(pkg) = &svc.package {
            args.extend(["-p".into(), OsString::from(pkg)]);
        }
        if let Some(bin) = &svc.bin {
            args.extend(["--bin".into(), OsString::from(bin)]);
        }
        if !svc.features.is_empty() {
            args.extend(["--features".into(), OsString::from(svc.features.join(","))]);
        }
        Ok(Self(args))
    }
}

struct WorkspaceCargoArgs(Vec<OsString>);

impl TryFrom<(&DxProjectConfig, ServePlatform, bool, &[OsString])> for WorkspaceCargoArgs {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(
        (config, platform, release, forward): (&DxProjectConfig, ServePlatform, bool, &[OsString]),
    ) -> Result<Self> {
        let mut args = vec![OsString::from("run")];
        if release {
            args.push(OsString::from("--release"));
        }
        match platform {
            ServePlatform::Desktop => args.extend(DesktopServeArgs::try_from((config, release))?.0),
            ServePlatform::Web => args.extend(WebServeArgs::try_from(config)?.0),
            ServePlatform::Tui => {
                args.extend(TuiServeArgs::try_from((config, forward))?.0);
                return Ok(Self(args));
            }
            ServePlatform::Mobile => {
                let mobile = config
                    .targets
                    .mobile
                    .as_ref()
                    .ok_or("Missing [targets.mobile] in vmux.toml")?;
                args.extend(["-p".into(), OsString::from(&mobile.package)]);
            }
            ServePlatform::Service => args.extend(ServiceServeArgs::try_from(config)?.0),
        }
        if !forward.is_empty() {
            args.push(OsString::from("--"));
            args.extend(forward.iter().cloned());
        }
        Ok(Self(args))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServePlan {
    pub project: ProjectKind,
    pub platform: ServePlatform,
    pub release: bool,
    pub work_dir: PathBuf,
    pub tailwind: Option<TailwindPlan>,
    pub frontend: Option<FrontendServePlan>,
    pub cargo_args: Vec<OsString>,
}

impl ServePlan {
    pub fn resolve(
        dir: &Path,
        platform: Option<ServePlatform>,
        release: bool,
        forward: &[OsString],
        env: &Environment,
    ) -> Result<Self> {
        let project = ProjectKind::detect(dir)?;
        let work_dir = project.root().to_path_buf();
        let (platform, tailwind, frontend, cargo_args) = match &project {
            ProjectKind::VmuxMonorepo { root } => {
                let config = DxProjectConfig::load(root)?;
                let platform = platform.unwrap_or(ServePlatform::Desktop);
                let tailwind =
                    TailwindPlan::detect_workspace(root, platform.tailwind_scope(), release)
                        .into_iter()
                        .next();
                let frontend = config
                    .targets
                    .frontend
                    .as_ref()
                    .map(|fe| FrontendPlanner { root, config: fe }.serve_plan(env))
                    .transpose()?;
                let args = WorkspaceCargoArgs::try_from((&config, platform, release, forward))?.0;
                (platform, tailwind, frontend, args)
            }
            ProjectKind::ExternalVmuxApp {
                root, bin, has_ui, ..
            } => {
                let frontend = DxProjectConfig::load(root)
                    .ok()
                    .and_then(|config| config.targets.frontend)
                    .map(|fe| FrontendPlanner { root, config: &fe }.serve_plan(env))
                    .transpose()?;
                let platform = platform.unwrap_or(if *has_ui {
                    ServePlatform::Desktop
                } else {
                    ServePlatform::Service
                });
                let tailwind = TailwindPlan::detect(root, release);
                let declared = project.declared_features();
                let feature = platform
                    .feature_candidates()
                    .iter()
                    .copied()
                    .find(|candidate| declared.iter().any(|item| item == candidate));
                let args = ExternalServeArgs {
                    bin: bin.as_deref(),
                    feature,
                    release,
                    forward,
                }
                .build();
                (platform, tailwind, frontend, args)
            }
        };
        Ok(Self {
            project,
            platform,
            release,
            work_dir,
            tailwind,
            frontend,
            cargo_args,
        })
    }

    pub fn is_monorepo_website_serve(invocation: &CliInvocation, root: &Path) -> bool {
        (invocation.command == "dx.serve")
            && vmux_ecs::cli::CliArgValue::from((invocation, "platform"))
                .0
                .is_none()
            && !vmux_ecs::cli::CliFlag::from((invocation, "release")).0
            && invocation
                .arguments
                .get("forward")
                .is_none_or(Vec::is_empty)
            && DxProjectConfig::load(root).is_ok_and(|config| {
                config
                    .targets
                    .web
                    .as_ref()
                    .is_some_and(|web| web.default_serve_website)
            })
    }

    pub fn tailwind_watch_args(&self) -> Option<Vec<OsString>> {
        let tailwind = self.tailwind.as_ref()?;
        let mut args = tailwind.args();
        args.push(OsString::from("--watch"));
        Some(args)
    }

    pub fn execute(&self, checkout: &Checkout, environment: Environment) -> Result<()> {
        NativeServe(Native::new(checkout, environment)).run(self)
    }
}

struct ExternalServeArgs<'a> {
    bin: Option<&'a str>,
    feature: Option<&'a str>,
    release: bool,
    forward: &'a [OsString],
}

impl ExternalServeArgs<'_> {
    fn build(&self) -> Vec<OsString> {
        let mut args = vec![OsString::from("run")];
        if self.release {
            args.push(OsString::from("--release"));
        }
        if let Some(bin) = self.bin {
            args.push(OsString::from("--bin"));
            args.push(OsString::from(bin));
        }
        if let Some(feature) = self.feature {
            args.push(OsString::from("--features"));
            args.push(OsString::from(feature));
        }
        if !self.forward.is_empty() {
            args.push(OsString::from("--"));
            args.extend(self.forward.iter().cloned());
        }
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn resolves_external_app_with_tailwind_watch_features_and_forwarded_args() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[features]
desktop = []
web = []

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

        let plan = ServePlan::resolve(
            &root,
            Some(ServePlatform::Web),
            true,
            &[OsString::from("--port"), OsString::from("8080")],
            &Environment::current(),
        )
        .unwrap();
        assert_eq!(plan.platform, ServePlatform::Web);
        assert!(plan.release);
        assert_eq!(
            plan.cargo_args,
            vec![
                OsString::from("run"),
                "--release".into(),
                "--features".into(),
                "web".into(),
                "--".into(),
                "--port".into(),
                "8080".into(),
            ]
        );
        assert_eq!(
            plan.tailwind_watch_args().unwrap(),
            vec![
                OsString::from("-i"),
                "assets/tailwind.css".into(),
                "-o".into(),
                "assets/tailwind.out.css".into(),
                "--minify".into(),
                "--watch".into(),
            ]
        );
    }

    #[test]
    fn resolves_workspace_platforms_and_auto_detects_desktop_tailwind() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("crates/sdk/demo_ui/assets")).unwrap();
        fs::write(
            root.join("vmux.toml"),
            r#"
[project]
name = "demo_ws"
kind = "workspace"

[targets.desktop]
package = "demo_desktop"
dev_features = "dev,full"
no_default_features_in_dev = true

[targets.service]
package = "demo_app"
bin = "demo_service"
features = ["service-daemon"]

[[assets.tailwind]]
platform = "desktop"
dir = "crates/sdk/demo_ui"
"#,
        )
        .unwrap();
        fs::write(
            root.join("crates/sdk/demo_ui/assets/index.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();

        let env = Environment::current();
        let desktop =
            ServePlan::resolve(&root, Some(ServePlatform::Desktop), false, &[], &env).unwrap();
        assert_eq!(desktop.platform, ServePlatform::Desktop);
        assert!(desktop.tailwind.is_some());
        assert_eq!(
            desktop.cargo_args,
            vec![
                OsString::from("run"),
                "-p".into(),
                "demo_desktop".into(),
                "--no-default-features".into(),
                "--features".into(),
                "dev,full".into(),
            ]
        );

        let service =
            ServePlan::resolve(&root, Some(ServePlatform::Service), true, &[], &env).unwrap();
        assert!(service.tailwind.is_none());
        assert!(service.cargo_args.contains(&OsString::from("--release")));
        assert!(service.cargo_args.contains(&OsString::from("demo_service")));
    }

    #[test]
    fn omits_undeclared_features_for_minimal_external_app() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("simple");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"simple\"\nversion = \"0.1.0\"\n\n[dependencies]\nvmux_sdk = \"0.0.35\"\n",
        )
        .unwrap();

        let plan = ServePlan::resolve(&root, None, false, &[], &Environment::current()).unwrap();
        assert_eq!(plan.platform, ServePlatform::Service);
        assert_eq!(plan.cargo_args, vec![OsString::from("run")]);
        assert!(plan.tailwind.is_none());
    }

    #[test]
    fn release_desktop_serve_omits_dev_features_and_uses_release_feature() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("vmux.toml"),
            r#"
[project]
name = "demo_ws"
kind = "workspace"

[targets.desktop]
package = "demo_desktop"
dev_features = "dev,full"
release_feature = "package"
no_default_features_in_dev = true
"#,
        )
        .unwrap();

        let release = ServePlan::resolve(
            &root,
            Some(ServePlatform::Desktop),
            true,
            &[],
            &Environment::current(),
        )
        .unwrap();
        assert_eq!(
            release.cargo_args,
            vec![
                OsString::from("run"),
                "--release".into(),
                "-p".into(),
                "demo_desktop".into(),
                "--features".into(),
                "package".into(),
            ]
        );
    }
}
