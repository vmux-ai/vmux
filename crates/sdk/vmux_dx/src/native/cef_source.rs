use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use depot::{BootstrappedDepotTools, DepotGitCommand, DepotGitPatch};
use distribution::{CefDistribution, CefDistributionInput};
use vmux_path::{AtomicPublication, BoundedSymlink};

use super::cef::CefManifestValue;
use super::{Native, NativeCargo, NativeEnvEq, NativeText};
use crate::Result;
use crate::environment::{CommandSpec, EnvVar};
use crate::execution::Execution;
use crate::fs_jobs::CreateDirAll;
use crate::platform::Host;
use std::process::Command;

mod depot;
mod distribution;

const MAX_CEF_TEXT_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct CefSourceBuilder;

impl TryFrom<&Native> for CefSourceBuilder {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let CefSourcePreflight {
            build,
            dist,
            cef_commit,
            chromium_version,
            depot_commit,
            expected,
        } = CefSourcePreflight::try_from(native)?;
        let BootstrappedDepotTools(automate, depot, old_path) =
            BootstrappedDepotTools::try_from((
                native,
                build.as_path(),
                cef_commit.as_str(),
                depot_commit.as_str(),
            ))?;
        let CefSourceSync { cef, mut common } = CefSourceSync::try_from((
            native,
            build.as_path(),
            automate.as_path(),
            depot.as_path(),
            cef_commit.as_str(),
            chromium_version.as_str(),
        ))?;
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("GN_DEFINES").into(), ("is_official_build=true").into());
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("CEF_ARCHIVE_FORMAT").into(), ("tar.bz2").into());
        common.extend(
            [
                "--no-update",
                "--force-build",
                "--force-distrib",
                "--minimal-distrib-only",
                "--no-debug-build",
                "--build-target=cefclient",
            ]
            .map(Into::into),
        );
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .remove(OsStr::new("PYTHONPATH"));
        <()>::try_from(NativeCargo::Tool(
            native.clone(),
            OsStr::new("python3"),
            &common,
        ))?;
        CefDistribution::try_from(CefDistributionInput {
            native,
            cef: &cef,
            dist: &dist,
            old_path: &old_path,
            cef_commit: &cef_commit,
            chromium_version: &chromium_version,
            depot_commit: &depot_commit,
            expected: &expected,
        })?;
        Ok(Self)
    }
}

pub(crate) struct PrintedCefManifest;

impl TryFrom<(&Native, &str)> for PrintedCefManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, key): (&Native, &str)) -> Result<Self> {
        println!("{}", CefManifestValue::try_from((native, key))?.0);
        Ok(Self)
    }
}

struct CefSourcePreflight {
    build: PathBuf,
    dist: PathBuf,
    cef_commit: String,
    chromium_version: String,
    depot_commit: String,
    expected: String,
}

impl TryFrom<&Native> for CefSourcePreflight {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        if !Host::IS_MACOS_ARM64 {
            return Err("CEF sources require macOS ARM64".into());
        }
        NativeText::try_from((
            native,
            OsStr::new("git-lfs"),
            [OsStr::new("--version")].as_slice(),
        ))?;
        let build = PathBuf::from(
            EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "CEF_BUILD_DIR",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| {
                OsString::from(
                    PathBuf::from(
                        EnvVar::from((
                            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                            "RUNNER_TEMP",
                        ))
                        .0
                        .map(OsStr::to_os_string)
                        .unwrap_or_else(|| OsString::from(env::temp_dir())),
                    )
                    .join("vmux-cef-build"),
                )
            }),
        );
        let dist = PathBuf::from(
            EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "CEF_DIST_DIR",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from(native.checkout.root.join("cef/dist"))),
        );
        if build == native.checkout.root || native.checkout.root.starts_with(&build) {
            return Err("CEF build directory overlaps repository sources".into());
        }
        CreateDirAll::try_from(build.clone())?;
        CreateDirAll::try_from(dist.clone())?;
        let capacity = NativeText::try_from((
            native,
            OsStr::new("df"),
            [OsStr::new("-Pk"), build.as_os_str()].as_slice(),
        ))?
        .0;
        let available: u64 = capacity
            .lines()
            .nth(1)
            .and_then(|line| line.split_whitespace().nth(3))
            .ok_or("Missing CEF filesystem capacity")?
            .parse()?;
        let usage = NativeText::try_from((
            native,
            OsStr::new("du"),
            [OsStr::new("-sk"), build.as_os_str()].as_slice(),
        ))?
        .0;
        let existing: u64 = usage
            .split_whitespace()
            .next()
            .ok_or("Missing CEF source usage")?
            .parse()?;
        if available + existing < 190 * 1024 * 1024 {
            return Err(
                "CEF sources require at least 190 GiB of available and existing build storage"
                    .into(),
            );
        }
        let cef_commit = CefManifestValue::try_from((native, "cef_commit"))?.0;
        let chromium_version = CefManifestValue::try_from((native, "chromium_version"))?.0;
        let depot_commit = CefManifestValue::try_from((native, "depot_tools_commit"))?.0;
        let expected = CefManifestValue::try_from((native, "artifact_sha256"))?.0;
        if expected.is_empty() && !NativeEnvEq::from((native, "CEF_ALLOW_UNPINNED", "1")).0 {
            return Err("CEF sources require a published archive checksum".into());
        }
        if !expected.is_empty()
            && (expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err("Invalid CEF archive checksum".into());
        }
        Ok(Self {
            build,
            dist,
            cef_commit,
            chromium_version,
            depot_commit,
            expected,
        })
    }
}

struct CefSourceSync {
    cef: PathBuf,
    common: Vec<OsString>,
}

impl TryFrom<(&Native, &Path, &Path, &Path, &str, &str)> for CefSourceSync {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (native, build, automate, depot, cef_commit, chromium_version): (
            &Native,
            &Path,
            &Path,
            &Path,
            &str,
            &str,
        ),
    ) -> Result<Self> {
        let source = build.join("chromium/src");
        let cef = source.join("cef");
        let common = vec![
            automate.as_os_str().to_owned(),
            format!("--download-dir={}", build.display()).into(),
            format!("--depot-tools-dir={}", depot.display()).into(),
            "--no-depot-tools-update".into(),
            format!("--checkout={cef_commit}").into(),
            format!("--chromium-checkout=refs/tags/{chromium_version}").into(),
            "--arm64-build".into(),
            "--no-chromium-history".into(),
            "--with-pgo-profiles".into(),
        ];
        if NativeEnvEq::from((native, "CEF_RESUME", "1")).0 {
            if !source.join(".git").is_dir() || !cef.is_dir() {
                return Err("CEF_RESUME requires initialized Chromium and CEF sources".into());
            }
        } else {
            let mut args = common.clone();
            args.extend(
                [
                    "--force-config",
                    "--force-clean",
                    "--no-build",
                    "--no-distrib",
                ]
                .map(Into::into),
            );
            <()>::try_from(NativeCargo::Tool(
                native.clone(),
                OsStr::new("python3"),
                &args,
            ))?;
        }
        let sync_marker = build.join(format!(".gclient-{chromium_version}"));
        let cef_patch = native
            .checkout
            .root
            .join("cef/patches/cef-safe-storage.patch");
        let chromium_patch = native
            .checkout
            .root
            .join("cef/patches/chromium-safe-storage.patch");
        if !sync_marker.is_file() {
            DepotGitPatch::try_from((native, cef.as_path(), cef_patch.as_path(), true))?;
            DepotGitPatch::try_from((native, source.as_path(), chromium_patch.as_path(), true))?;
            let fetch_spec = format!("+refs/tags/{chromium_version}:refs/tags/{chromium_version}");
            DepotGitCommand::try_from((
                native,
                source.as_path(),
                [
                    "config",
                    "--replace-all",
                    "remote.origin.fetch",
                    fetch_spec.as_str(),
                ]
                .as_slice(),
            ))?;
            let mut command = Command::from(CommandSpec(
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "gclient",
                &build.join("chromium"),
            ));
            command
                .args([
                    "sync",
                    "--nohooks",
                    "--no-history",
                    "--shallow",
                    "--revision",
                ])
                .arg(format!("src@refs/tags/{chromium_version}"));
            <()>::try_from(Execution::from(command))?;
            AtomicPublication::from((sync_marker.as_ref(), b"".as_slice())).result?;
        }
        let hooks_marker = build.join(format!(".gclient-hooks-{chromium_version}"));
        if !hooks_marker.is_file() {
            let mut command = Command::from(CommandSpec(
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "gclient",
                &build.join("chromium"),
            ));
            command.arg("runhooks");
            <()>::try_from(Execution::from(command))?;
            AtomicPublication::from((hooks_marker.as_ref(), b"".as_slice())).result?;
        }
        CefPatches::try_from((
            native,
            source.as_path(),
            cef.as_path(),
            depot,
            chromium_version,
            cef_patch.as_path(),
            chromium_patch.as_path(),
        ))?;
        Ok(Self { cef, common })
    }
}

struct CefPatches(());

impl TryFrom<(&Native, &Path, &Path, &Path, &str, &Path, &Path)> for CefPatches {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (native, source, cef, depot, chromium_version, cef_patch, chromium_patch): (
            &Native,
            &Path,
            &Path,
            &Path,
            &str,
            &Path,
            &Path,
        ),
    ) -> Result<Self> {
        <()>::try_from(NativeCargo::Tool(
            native.clone(),
            OsStr::new("python3"),
            &[
                source.join("build/util/lastchange.py").into_os_string(),
                "-o".into(),
                source.join("build/util/LASTCHANGE").into_os_string(),
            ],
        ))?;
        <()>::try_from(NativeCargo::Tool(
            native.clone(),
            OsStr::new("python3"),
            &[
                source.join("tools/update_pgo_profiles.py").into_os_string(),
                "--target".into(),
                "mac-arm".into(),
                "update".into(),
                "--gs-url-base=chromium-optimization-profiles/pgo_profiles".into(),
            ],
        ))?;
        <()>::try_from(NativeCargo::Tool(
            native.clone(),
            OsStr::new("python3"),
            &[
                source
                    .join("v8/tools/builtins-pgo/download_profiles.py")
                    .into_os_string(),
                "download".into(),
                "--depot-tools".into(),
                depot.as_os_str().to_owned(),
                "--check-v8-revision".into(),
            ],
        ))?;
        let compatibility = String::try_from(BoundedSymlink(
            (cef.join("CHROMIUM_BUILD_COMPATIBILITY.txt")).as_ref(),
            MAX_CEF_TEXT_BYTES,
        ))?;
        if !compatibility.lines().any(|line| {
            line.contains("chromium_checkout")
                && line.contains(&format!("refs/tags/{chromium_version}"))
        }) {
            return Err("CEF and Chromium source revisions disagree".into());
        }
        DepotGitPatch::try_from((native, cef, cef_patch, false))?;
        DepotGitPatch::try_from((native, source, chromium_patch, false))?;
        DepotGitCommand::try_from((
            native,
            cef,
            [
                "diff",
                "--check",
                "--",
                "BUILD.gn",
                "libcef/common/base_impl.cc",
            ]
            .as_slice(),
        ))?;
        DepotGitCommand::try_from((
            native,
            source,
            [
                "diff",
                "--check",
                "--",
                "chrome/browser/browser_process_impl.cc",
                "components/os_crypt/async/browser/keychain_key_provider.h",
                "components/os_crypt/async/browser/keychain_key_provider.mm",
            ]
            .as_slice(),
        ))?;
        Ok(Self(()))
    }
}
