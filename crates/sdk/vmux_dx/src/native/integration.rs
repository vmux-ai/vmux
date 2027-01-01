use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use vmux_path::AtomicPublication;

use super::cache::{SeedKey, TargetRelocator};
use super::cef::{CefHelper, CefInstaller, CefManifest};
use super::cef_source::{CefSourceBuilder, PrintedCefManifest};
use super::conformance::ConformanceRunner;
use super::dependencies::{
    DioxusBinary, InstalledBinaryen, InstalledPackageTools, TailwindInstaller,
};
use super::ios::resources::{IosResources, IosVerifier};
use super::ios::{IosRelease, PackagedIosRelease};
use super::release::{NightlyVersion, ReleaseMetadataUpdater, WorkspaceRelease};
use super::{Native, NativeCopy, NativeIncremental, NativeRun, NativeText};
use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;
use crate::fs_jobs::CreateDirAll;
use crate::product::ProductMetadata;
use std::process::Command;

pub(crate) struct IntegrationDispatcher<'a>(
    pub(crate) Native,
    pub(crate) &'a str,
    pub(crate) &'a [OsString],
);

impl TryFrom<IntegrationDispatcher<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        IntegrationDispatcher(native, task, args): IntegrationDispatcher<'_>,
    ) -> Result<Self> {
        match task {
            "host-config" => {
                println!("{}", ProductMetadata::try_from(&native)?);
                Ok(())
            }
            "package-binaries" | "before-package" | "finalize-package" | "verify-web-bundle"
            | "verify-bundle" => Err("Packaging requires its registered ECS systems".into()),
            "install-cef" => CefInstaller::try_from(&native).map(|_| ()),
            "build-cef" => CefSourceBuilder::try_from(&native).map(|_| ()),
            "cef-manifest" => PrintedCefManifest::try_from((
                &native,
                args.first()
                    .and_then(|arg| arg.to_str())
                    .ok_or("Missing CEF metadata key")?,
            ))
            .map(|_| ()),
            "validate-cef" => {
                let manifest = CefManifest(native.clone());
                let path = args
                    .first()
                    .map(PathBuf::from)
                    .unwrap_or(PathBuf::try_from(&manifest)?);
                CefManifest::try_from((&native, path.as_path())).map(|_| ())
            }
            "install-helper" => CefHelper::try_from(&native).map(|_| ()),
            "install-package-tools" => InstalledPackageTools::try_from(&native).map(|_| ()),
            "install-dioxus" => DioxusBinary::try_from(native).map(|_| ()),
            "install-binaryen" => InstalledBinaryen::try_from(&native).map(|_| ()),
            "install-tailwindcss" => TailwindInstaller::try_from(&native).map(|_| ()),
            "ios-resources" => IosResources::try_from(&native).map(|_| ()),
            "ios-release" => PackagedIosRelease::try_from(&native).map(|_| ()),
            "ios-upload" => IosRelease::try_from(native).map(|_| ()),
            "ios-verify" => Self::try_from(IosVerifier(
                native,
                args.iter().any(|arg| arg == "--signed"),
            )),
            "extension-conformance" => ConformanceRunner::try_from(native).map(|_| ()),
            "setup-hooks" => Self::try_from(&GitHooks(native)),
            "target-seed-key" => {
                println!("{}", SeedKey::try_from(&native)?.0);
                Ok(())
            }
            "relocate-target" => {
                if args.len() != 3 {
                    return Err("relocate-target requires staging, source, and destination".into());
                }
                TargetRelocator::try_from((
                    Path::new(&args[0]),
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                ))
                .map(|_| ())
            }
            "nightly-version" => NightlyVersion::try_from(args).map(|_| ()),
            "release-artifacts" => WorkspaceRelease::try_from((
                native,
                args.first()
                    .and_then(|arg| arg.to_str())
                    .ok_or("Missing release version")?,
            ))
            .map(|_| ()),
            "update-release-metadata" => {
                ReleaseMetadataUpdater::try_from((&native, args.iter().any(|arg| arg == "--check")))
                    .map(|_| ())
            }
            "pre-push" => GitHooks::try_from(native).map(|_| ()),
            _ => Err(format!("Unknown external integration: {task}").into()),
        }
    }
}

pub(crate) struct GitHooks(pub(crate) Native);

impl TryFrom<&GitHooks> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(hooks: &GitHooks) -> Result<Self> {
        let binary = crate::repository::CheckoutToolsRoot::from((
            &hooks.0.checkout,
            &Environment::from(&hooks.0),
        ))
        .0
        .join(".vmux/bin/vmux");
        NativeCopy::try_from((env::current_exe()?.as_path(), binary.as_path()))?;
        let path = NativeText::try_from((
            &hooks.0,
            OsStr::new("git"),
            [
                OsStr::new("rev-parse"),
                OsStr::new("--path-format=absolute"),
                OsStr::new("--git-common-dir"),
            ]
            .as_slice(),
        ))?
        .0;
        let directory = PathBuf::from(path.trim()).join("hooks");
        CreateDirAll::try_from(directory.clone())?;
        let hook = directory.join("pre-push");
        AtomicPublication::from((
            hook.as_ref(),
            b"#!/bin/sh\nexec \"$(git rev-parse --show-toplevel)/scripts/hooks/pre-push\" \"$@\"\n"
                .as_slice(),
            0o755,
        ))
        .result?;
        Ok(())
    }
}

impl From<&GitHooks> for bool {
    fn from(hooks: &GitHooks) -> Self {
        let Ok(NativeText(path)) = NativeText::try_from((
            &hooks.0,
            OsStr::new("git"),
            [
                OsStr::new("rev-parse"),
                OsStr::new("--path-format=absolute"),
                OsStr::new("--git-common-dir"),
            ]
            .as_slice(),
        )) else {
            return false;
        };
        PathBuf::from(path.trim()).join("hooks/pre-push").is_file()
    }
}

impl TryFrom<Native> for GitHooks {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: Native) -> Result<Self> {
        let target = crate::repository::CheckoutToolsRoot::from((
            &native.checkout,
            &Environment::from(&native),
        ))
        .0
        .join(".vmux/cargo");
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("CARGO_TARGET_DIR").into(), (target.as_os_str()).into());
        for args in [
            vec!["test", "-p", "vmux_dx", "--lib"],
            vec![
                "test",
                "-p",
                "vmux_dx",
                "--features",
                "ci,ci-syntax,package,typegen",
                "--lib",
                "--test",
                "architecture",
                "--test",
                "typegen",
            ],
            vec![
                "test",
                "-p",
                "vmux_cli",
                "--no-default-features",
                "--features",
                "dx,ci-syntax",
                "--test",
                "dx",
                "--",
                "--test-threads=1",
            ],
            vec!["fmt", "--all", "--", "--check"],
            vec![
                "test",
                "-p",
                "vmux_dx",
                "--test",
                "conventions",
                "--test",
                "policy",
            ],
        ] {
            let mut command = Command::from(CommandSpec(
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                EnvVar::from((
                    &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                    "CARGO_BIN",
                ))
                .0
                .map(OsStr::to_os_string)
                .unwrap_or_else(|| OsString::from("cargo")),
                &native.checkout.root,
            ));
            command.env(
                "CARGO_INCREMENTAL",
                NativeIncremental::from((&native, Some(OsStr::new(args[0])))).0,
            );
            command.args(args);
            <()>::try_from(Execution::from(command))?;
        }
        NativeRun::try_from((
            &native,
            OsStr::new("git"),
            [OsStr::new("diff"), OsStr::new("--check")].as_slice(),
        ))?;
        Ok(Self(native))
    }
}
