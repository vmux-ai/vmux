use std::ffi::OsString;

use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::Plans;
use crate::cargo;
use crate::debug;
use crate::project_config::DxProjectConfig;
use crate::steps::{AutoTailwindStep, HelperStep, NativeToolsStep};

struct DesktopBundleArgs<'a>(&'a DxProjectConfig);

impl DesktopBundleArgs<'_> {
    fn helper_args(&self) -> Option<Vec<OsString>> {
        let helpers = &self.0.targets.desktop.as_ref()?.helpers;
        if helpers.is_empty() {
            return None;
        }
        let mut args = vec![OsString::from("build")];
        for helper in helpers {
            args.extend(["-p".into(), OsString::from(&helper.package)]);
        }
        Some(args)
    }

    fn service_args(&self) -> Option<Vec<OsString>> {
        let service = self.0.targets.desktop.as_ref()?.service_daemon.as_ref()?;
        let mut args = vec![
            OsString::from("build"),
            "-p".into(),
            OsString::from(&service.package),
            "--bin".into(),
            OsString::from(&service.bin),
        ];
        if let Some(features) = &service.features {
            args.extend(["--features".into(), OsString::from(features)]);
        }
        Some(args)
    }

    fn app_args(&self, invocation: &CliInvocation, forwarded: &mut Vec<OsString>) -> Vec<OsString> {
        let desktop = self.0.targets.desktop.as_ref();
        let pkg = crate::project_config::DxProjectConfigOps(self.0).desktop_package();
        let bin = crate::project_config::DxProjectConfigOps(self.0).desktop_bin();
        let mut args: Vec<OsString> = if cfg!(target_os = "macos") {
            vec![
                "rustc".into(),
                "-p".into(),
                pkg.into(),
                "--bin".into(),
                bin.into(),
            ]
        } else {
            vec!["build".into(), "-p".into(), pkg.into()]
        };
        if desktop.is_some_and(|d| d.no_default_features_in_dev) {
            args.push("--no-default-features".into());
        }
        if let Some(features) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("features") {
            args.extend(["--features".into(), features.to_owned()]);
        } else if let Some(default_features) = desktop.and_then(|d| d.dev_features.as_deref()) {
            args.extend(["--features".into(), OsString::from(default_features)]);
        }
        args.append(forwarded);
        if cfg!(target_os = "macos") && desktop.is_some_and(|d| d.macos_headerpad) {
            args.extend(["--", "-C", "link-arg=-Wl,-headerpad,1000"].map(OsString::from));
        }
        args
    }
}

impl Plans<'_, '_> {
    pub(super) fn desktop_bundle_dev(
        &mut self,
        entity: Entity,
        invocation: &CliInvocation,
        config: &DxProjectConfig,
        forwarded: &mut Vec<OsString>,
        tail: &mut crate::Tail,
    ) {
        let builder = DesktopBundleArgs(config);
        self.step(entity, tail, "Prepare native tools", NativeToolsStep);
        self.step(
            entity,
            tail,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: "desktop".into(),
                minify: false,
            },
        );
        self.request(
            entity,
            tail,
            "Prepare signing identity",
            debug::IdentityRequest { print: false },
        );
        if crate::project_config::DxProjectConfigOps(config)
            .cef()
            .is_some()
        {
            self.step(entity, tail, "Prepare CEF helper", HelperStep);
        }
        self.request(entity, tail, "Invalidate old artifact", debug::Clear);
        if let Some(arguments) = builder.helper_args() {
            self.request(
                entity,
                tail,
                "Build helper binaries",
                cargo::Run { arguments },
            );
        }
        if let Some(arguments) = builder.service_args() {
            self.request(
                entity,
                tail,
                "Build service daemon",
                cargo::Run { arguments },
            );
        }
        let arguments = builder.app_args(invocation, forwarded);
        self.request(entity, tail, "Build desktop app", cargo::Run { arguments });
        if cfg!(target_os = "macos") {
            self.request(entity, tail, "Sign debug binaries", debug::Sign);
            self.request(entity, tail, "Bundle debug app", debug::Bundle);
        }
        self.request(
            entity,
            tail,
            "Verify and publish debug artifact",
            debug::Publish,
        );
    }
}
