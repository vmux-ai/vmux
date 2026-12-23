use std::ffi::OsString;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::cli::CliInvocation;

use super::Plans;
use crate::cargo;
use crate::debug;
use crate::platform::{DxPlatform, Host};
use crate::project_config::DxProjectConfig;
use crate::steps::{AutoTailwindStep, HelperStep, NativeToolsStep};

#[derive(SystemParam)]
pub(super) struct DesktopBundlePlans<'w, 's> {
    pub(super) plans: Plans<'w, 's>,
}

impl DesktopBundlePlans<'_, '_> {
    pub(super) fn desktop_bundle_dev(
        &mut self,
        entity: Entity,
        invocation: &CliInvocation,
        config: &DxProjectConfig,
        forwarded: &mut Vec<OsString>,
        tail: &mut crate::Tail,
    ) {
        let desktop = config.targets.desktop.as_ref();
        let helper_args = desktop.and_then(|d| {
            (!d.helpers.is_empty()).then(|| {
                let mut args = vec![OsString::from("build")];
                for h in &d.helpers {
                    args.extend(["-p".into(), OsString::from(&h.package)]);
                }
                args
            })
        });
        let service_args = desktop.and_then(|d| d.service_daemon.as_ref()).map(|s| {
            let mut args = ["build", "-p", &s.package, "--bin", &s.bin]
                .map(OsString::from)
                .to_vec();
            if let Some(features) = &s.features {
                args.extend(["--features".into(), OsString::from(features)]);
            }
            args
        });
        let (pkg, bin) = (
            config.targets.desktop_package(&config.project.name),
            config.targets.desktop_bin(&config.project.name),
        );
        let mut app_args = if Host::is_macos() {
            ["rustc", "-p", pkg, "--bin", bin]
                .map(OsString::from)
                .to_vec()
        } else {
            ["build", "-p", pkg].map(OsString::from).to_vec()
        };
        if desktop.is_some_and(|d| d.no_default_features_in_dev) {
            app_args.push("--no-default-features".into());
        }
        if let Some(features) = vmux_ecs::cli::CliArgOsValue::from((invocation, "features")).0 {
            app_args.extend(["--features".into(), features.to_owned()]);
        } else if let Some(default_features) = desktop.and_then(|d| d.dev_features.as_deref()) {
            app_args.extend(["--features".into(), OsString::from(default_features)]);
        }
        app_args.append(forwarded);
        if Host::is_macos() && desktop.is_some_and(|d| d.macos_headerpad) {
            app_args.extend(["--", "-C", "link-arg=-Wl,-headerpad,1000"].map(OsString::from));
        }
        let p = &mut self.plans;
        p.step(entity, tail, "Prepare native tools", NativeToolsStep);
        let tailwind = AutoTailwindStep {
            platform: "desktop".into(),
            minify: false,
        };
        p.step(entity, tail, "Build Tailwind stylesheet", tailwind);
        let identity = debug::IdentityRequest { print: false };
        p.request(entity, tail, "Prepare signing identity", identity);
        if config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.cef.as_ref())
            .is_some()
        {
            p.step(entity, tail, "Prepare CEF helper", HelperStep);
        }
        p.request(entity, tail, "Invalidate old artifact", debug::Clear);
        for (label, arguments) in [
            ("Build helper binaries", helper_args),
            ("Build service daemon", service_args),
            ("Build desktop app", Some(app_args)),
        ] {
            if let Some(arguments) = arguments {
                p.request(entity, tail, label, cargo::Run { arguments });
            }
        }
        if Host::is_macos() {
            p.request(entity, tail, "Sign debug binaries", debug::Sign);
            p.request(entity, tail, "Bundle debug app", debug::Bundle);
        }
        p.request(
            entity,
            tail,
            "Verify and publish debug artifact",
            debug::Publish,
        );
    }
}
