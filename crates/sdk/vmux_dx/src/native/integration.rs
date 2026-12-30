use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use vmux_path::AtomicFile;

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
use crate::environment::Environment;
use crate::execution::Execution;
use crate::fs_jobs::CreateDirAll;
use crate::product::ProductMetadata;

pub(crate) struct IntegrationDispatcher(pub(crate) Native);

impl IntegrationDispatcher {
    pub(crate) fn run(&self, task: &str, args: &[OsString]) -> Result<()> {
        match task {
            "host-config" => {
                println!("{}", ProductMetadata::try_from(&self.0)?.json());
                Ok(())
            }
            "package-binaries" | "before-package" | "finalize-package" | "verify-web-bundle"
            | "verify-bundle" => Err("Packaging requires its registered ECS systems".into()),
            "install-cef" => CefInstaller::try_from(&self.0).map(|_| ()),
            "build-cef" => CefSourceBuilder::try_from(&self.0).map(|_| ()),
            "cef-manifest" => PrintedCefManifest::try_from((
                &self.0,
                args.first()
                    .and_then(|arg| arg.to_str())
                    .ok_or("Missing CEF metadata key")?,
            ))
            .map(|_| ()),
            "validate-cef" => {
                let manifest = CefManifest(self.0.clone());
                let path = args
                    .first()
                    .map(PathBuf::from)
                    .unwrap_or(manifest.framework()?);
                manifest.validate(&path)
            }
            "install-helper" => CefHelper::try_from(&self.0).map(|_| ()),
            "install-package-tools" => InstalledPackageTools::try_from(&self.0).map(|_| ()),
            "install-dioxus" => DioxusBinary::try_from(self.0.clone()).map(|_| ()),
            "install-binaryen" => InstalledBinaryen::try_from(&self.0).map(|_| ()),
            "install-tailwindcss" => TailwindInstaller::try_from(&self.0).map(|_| ()),
            "ios-resources" => IosResources::try_from(&self.0).map(|_| ()),
            "ios-release" => PackagedIosRelease::try_from(&self.0).map(|_| ()),
            "ios-upload" => IosRelease::try_from(self.0.clone()).map(|_| ()),
            "ios-verify" => {
                IosVerifier(self.0.clone()).verify(args.iter().any(|arg| arg == "--signed"))
            }
            "extension-conformance" => ConformanceRunner::try_from(self.0.clone()).map(|_| ()),
            "setup-hooks" => GitHooks(self.0.clone()).install(),
            "target-seed-key" => {
                println!("{}", SeedKey::try_from(&self.0)?.0);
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
                self.0.clone(),
                args.first()
                    .and_then(|arg| arg.to_str())
                    .ok_or("Missing release version")?,
            ))
            .map(|_| ()),
            "update-release-metadata" => {
                ReleaseMetadataUpdater::try_from((&self.0, args.iter().any(|arg| arg == "--check")))
                    .map(|_| ())
            }
            "pre-push" => GitHooks::try_from(self.0.clone()).map(|_| ()),
            _ => Err(format!("Unknown external integration: {task}").into()),
        }
    }
}

pub(crate) struct GitHooks(pub(crate) Native);

impl GitHooks {
    pub(crate) fn install(&self) -> Result<()> {
        let binary = crate::repository::CheckoutToolsRoot::from((
            &self.0.checkout,
            &Environment::from(&self.0),
        ))
        .0
        .join(".vmux/bin/vmux");
        NativeCopy::try_from((env::current_exe()?.as_path(), binary.as_path()))?;
        let path = NativeText::try_from((
            &self.0,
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
        AtomicFile::write_with_mode(
            &hook,
            b"#!/bin/sh\nexec \"$(git rev-parse --show-toplevel)/scripts/hooks/pre-push\" \"$@\"\n",
            0o755,
        )?;
        Ok(())
    }

    pub(crate) fn is_installed(&self) -> bool {
        let Ok(NativeText(path)) = NativeText::try_from((
            &self.0,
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
        native.env_set("CARGO_TARGET_DIR", target.as_os_str());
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
            let mut command = native.command(native.get("CARGO_BIN", "cargo"));
            command.env(
                "CARGO_INCREMENTAL",
                NativeIncremental::from((&native, Some(OsStr::new(args[0])))).0,
            );
            command.args(args);
            Execution::new(command).run()?;
        }
        NativeRun::try_from((
            &native,
            OsStr::new("git"),
            [OsStr::new("diff"), OsStr::new("--check")].as_slice(),
        ))?;
        Ok(Self(native))
    }
}
