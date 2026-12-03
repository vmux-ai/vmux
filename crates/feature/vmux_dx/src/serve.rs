use std::ffi::OsString;
use std::path::{Path, PathBuf};

use vmux_ecs::cli::CliInvocation;

use crate::Result;
use crate::driver::native::Native;
use crate::environment::Environment;
use crate::project_kind::{ProjectKind, ProjectManifest};
use crate::repository::Checkout;
use crate::tailwind::{TailwindConfig, TailwindPlan};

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

    fn monorepo_cargo_args(self, release: bool, forward: &[OsString]) -> Vec<OsString> {
        let mut args = vec![OsString::from("run")];
        if release {
            args.push(OsString::from("--release"));
        }
        let target: &[&str] = match self {
            Self::Desktop => &[
                "-p",
                "vmux_desktop",
                "--no-default-features",
                "--features",
                "dev,full",
            ],
            Self::Web => &[
                "-p",
                "vmux_examples",
                "--example",
                "web",
                "--features",
                "web",
            ],
            Self::Tui => {
                args.extend(["-p", "vmux_cli", "--", "tui"].map(OsString::from));
                args.extend(forward.iter().cloned());
                return args;
            }
            Self::Mobile => &["-p", "vmux_examples", "--example", "mobile"],
            Self::Service => &[
                "-p",
                "vmux_app",
                "--bin",
                "vmux_service",
                "--features",
                "service-daemon",
            ],
        };
        args.extend(target.iter().map(OsString::from));
        if !forward.is_empty() {
            args.push(OsString::from("--"));
            args.extend(forward.iter().cloned());
        }
        args
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServePlan {
    pub project: ProjectKind,
    pub platform: ServePlatform,
    pub release: bool,
    pub work_dir: PathBuf,
    pub tailwind: Option<TailwindPlan>,
    pub cargo_args: Vec<OsString>,
}

impl ServePlan {
    pub fn resolve(
        dir: &Path,
        platform: Option<ServePlatform>,
        release: bool,
        forward: &[OsString],
    ) -> Result<Self> {
        let project = ProjectManifest::detect(dir)?;
        let work_dir = project.root().to_path_buf();
        let (platform, tailwind, cargo_args) = match &project {
            ProjectKind::VmuxMonorepo { root } => {
                let platform = platform.unwrap_or(ServePlatform::Desktop);
                let tailwind =
                    TailwindPlan::detect_workspace(root, platform.tailwind_scope(), release)
                        .into_iter()
                        .next();
                let args = platform.monorepo_cargo_args(release, forward);
                (platform, tailwind, args)
            }
            ProjectKind::ExternalVmuxApp {
                root, bin, has_ui, ..
            } => {
                let platform = platform.unwrap_or(if *has_ui {
                    ServePlatform::Desktop
                } else {
                    ServePlatform::Service
                });
                let tailwind = TailwindConfig::detect(root, release);
                let declared = project.declared_features();
                let feature = platform
                    .feature_candidates()
                    .iter()
                    .copied()
                    .find(|candidate| declared.iter().any(|item| item == candidate));
                let args = Self::external_cargo_args(bin.as_deref(), feature, release, forward);
                (platform, tailwind, args)
            }
        };
        Ok(Self {
            project,
            platform,
            release,
            work_dir,
            tailwind,
            cargo_args,
        })
    }

    pub fn is_monorepo_website_serve(invocation: &CliInvocation, root: &Path) -> bool {
        invocation.is("dx.serve")
            && ProjectKind::is_monorepo_root(root)
            && invocation.value("platform").is_none()
            && !invocation.flag("release")
            && invocation
                .arguments
                .get("forward")
                .is_none_or(Vec::is_empty)
    }

    pub fn tailwind_watch_args(&self) -> Option<Vec<OsString>> {
        let tailwind = self.tailwind.as_ref()?;
        let mut args = tailwind.args();
        args.push(OsString::from("--watch"));
        Some(args)
    }

    pub fn execute(&self, checkout: &Checkout, environment: Environment) -> Result<()> {
        let mut native = Native::new(checkout, environment);
        native.serve(self)
    }

    fn external_cargo_args(
        bin: Option<&str>,
        feature: Option<&str>,
        release: bool,
        forward: &[OsString],
    ) -> Vec<OsString> {
        let mut args = vec![OsString::from("run")];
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
        if !forward.is_empty() {
            args.push(OsString::from("--"));
            args.extend(forward.iter().cloned());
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
    fn resolves_monorepo_platforms_and_auto_detects_desktop_tailwind() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("crates/app/vmux_desktop")).unwrap();
        fs::create_dir_all(root.join("crates/util/vmux_ui/assets")).unwrap();
        fs::write(
            root.join("crates/app/vmux_desktop/Cargo.toml"),
            "[package]\nname = \"vmux_desktop\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            root.join("crates/util/vmux_ui/assets/index.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();

        let desktop = ServePlan::resolve(&root, Some(ServePlatform::Desktop), false, &[]).unwrap();
        assert_eq!(desktop.platform, ServePlatform::Desktop);
        assert!(desktop.tailwind.is_some());
        assert_eq!(
            desktop.cargo_args,
            vec![
                OsString::from("run"),
                "-p".into(),
                "vmux_desktop".into(),
                "--no-default-features".into(),
                "--features".into(),
                "dev,full".into(),
            ]
        );

        let service = ServePlan::resolve(&root, Some(ServePlatform::Service), true, &[]).unwrap();
        assert!(service.tailwind.is_none());
        assert!(service.cargo_args.contains(&OsString::from("--release")));
        assert!(service.cargo_args.contains(&OsString::from("vmux_service")));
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

        let plan = ServePlan::resolve(&root, None, false, &[]).unwrap();
        assert_eq!(plan.platform, ServePlatform::Service);
        assert_eq!(plan.cargo_args, vec![OsString::from("run")]);
        assert!(plan.tailwind.is_none());
    }
}
