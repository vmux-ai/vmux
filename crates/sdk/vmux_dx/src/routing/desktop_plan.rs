use std::ffi::OsString;

use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

use super::{PushRequest, PushStep};
use crate::cargo;
use crate::debug;
use crate::platform::Host;
use crate::project_config::DxProjectConfig;
use crate::steps::{AutoTailwindStep, HelperStep, NativeToolsStep};

pub(super) struct PushDesktopDevPlan {
    pub(super) entity: Entity,
    pub(super) invocation: CliInvocation,
    pub(super) config: DxProjectConfig,
    pub(super) forwarded: Vec<OsString>,
}

impl Command for PushDesktopDevPlan {
    type Out = ();

    fn apply(mut self, world: &mut World) {
        let entity = self.entity;
        let desktop = self.config.targets.desktop.as_ref();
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
            self.config
                .targets
                .desktop_package(&self.config.project.name),
            self.config.targets.desktop_bin(&self.config.project.name),
        );
        let mut app_args = if Host::IS_MACOS {
            ["rustc", "-p", pkg, "--bin", bin]
                .map(OsString::from)
                .to_vec()
        } else {
            ["build", "-p", pkg].map(OsString::from).to_vec()
        };
        if desktop.is_some_and(|d| d.no_default_features_in_dev) {
            app_args.push("--no-default-features".into());
        }
        if let Some(features) = vmux_ecs::cli::CliArgOsValue::from((&self.invocation, "features")).0
        {
            app_args.extend(["--features".into(), features.to_owned()]);
        } else if let Some(default_features) = desktop.and_then(|d| d.dev_features.as_deref()) {
            app_args.extend(["--features".into(), OsString::from(default_features)]);
        }
        app_args.append(&mut self.forwarded);
        if Host::IS_MACOS && desktop.is_some_and(|d| d.macos_headerpad) {
            app_args.extend(["--", "-C", "link-arg=-Wl,-headerpad,1000"].map(OsString::from));
        }
        PushStep::from((entity, "Prepare native tools", NativeToolsStep)).apply(world);
        let tailwind = AutoTailwindStep {
            platform: "desktop".into(),
            minify: false,
        };
        PushStep::from((entity, "Build Tailwind stylesheet", tailwind)).apply(world);
        let identity = debug::ResolveIdentity { print: false };
        PushRequest::from((entity, "Prepare signing identity", identity)).apply(world);
        let has_cef = self
            .config
            .packaging
            .as_ref()
            .and_then(|pkg| pkg.cef.as_ref())
            .is_some();
        if has_cef {
            PushStep::from((entity, "Prepare CEF helper", HelperStep)).apply(world);
        }
        PushRequest::from((entity, "Invalidate old artifact", debug::Clear)).apply(world);
        for (label, arguments) in [
            ("Build helper binaries", helper_args),
            ("Build service daemon", service_args),
            ("Build desktop app", Some(app_args)),
        ] {
            if let Some(arguments) = arguments {
                PushRequest::from((entity, label, cargo::Run { arguments })).apply(world);
            }
        }
        if Host::IS_MACOS {
            PushRequest::from((entity, "Sign debug binaries", debug::Sign)).apply(world);
            PushRequest::from((entity, "Bundle debug app", debug::Bundle)).apply(world);
        }
        PushRequest::from((entity, "Verify and publish debug artifact", debug::Publish))
            .apply(world);
    }
}
