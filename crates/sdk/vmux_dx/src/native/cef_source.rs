use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use depot::{DepotGit, DepotTools};
use distribution::CefDistribution;
use vmux_job::Job;
use vmux_path::{AtomicFile, BoundedFile};

use super::cef::CefManifest;
use super::{Native, NativeCargo, NativeCommand};
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::CreateDirAll;
use crate::platform::{DxPlatform, Host};

mod depot;
mod distribution;

const MAX_CEF_TEXT_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct CefSourceBuilder(pub(crate) Native);

impl CefSourceBuilder {
    pub(crate) fn build(&self) -> Result<()> {
        let (build, dist, cef_commit, chromium_version, depot_commit, expected) =
            CefSourcePreflight(self.0.clone()).prepare()?;
        let (automate, depot, old_path) =
            DepotTools(self.0.clone()).bootstrap(&build, &cef_commit, &depot_commit)?;
        let (cef, mut common) = CefSourceSync(self.0.clone()).sync(
            &build,
            &automate,
            &depot,
            &cef_commit,
            &chromium_version,
        )?;
        self.0.env_set("GN_DEFINES", "is_official_build=true");
        self.0.env_set("CEF_ARCHIVE_FORMAT", "tar.bz2");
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
        self.0.env_remove("PYTHONPATH");
        NativeCargo(self.0.clone()).tool(OsStr::new("python3"), &common)?;
        CefDistribution(self.0.clone()).package(
            &cef,
            &dist,
            &old_path,
            &cef_commit,
            &chromium_version,
            &depot_commit,
            &expected,
        )
    }

    pub(crate) fn manifest(&self, key: &str) -> Result<()> {
        println!("{}", CefManifest(self.0.clone()).value(key)?);
        Ok(())
    }
}

struct CefSourcePreflight(Native);

impl CefSourcePreflight {
    fn prepare(&self) -> Result<(PathBuf, PathBuf, String, String, String, String)> {
        if !Host::is_macos_arm64() {
            return Err("CEF sources require macOS ARM64".into());
        }
        let command = NativeCommand(self.0.clone());
        command.text("git-lfs", &[OsStr::new("--version")])?;
        let build = PathBuf::from(self.0.get(
            "CEF_BUILD_DIR",
            PathBuf::from(self.0.get("RUNNER_TEMP", std::env::temp_dir())).join("vmux-cef-build"),
        ));
        let dist = PathBuf::from(
            self.0
                .get("CEF_DIST_DIR", self.0.checkout.root.join("cef/dist")),
        );
        if build == self.0.checkout.root || self.0.checkout.root.starts_with(&build) {
            return Err("CEF build directory overlaps repository sources".into());
        }
        CreateDirAll(build.clone()).run()?;
        CreateDirAll(dist.clone()).run()?;
        let capacity = command.text("df", &[OsStr::new("-Pk"), build.as_os_str()])?;
        let available: u64 = capacity
            .lines()
            .nth(1)
            .and_then(|line| line.split_whitespace().nth(3))
            .ok_or("Missing CEF filesystem capacity")?
            .parse()?;
        let usage = command.text("du", &[OsStr::new("-sk"), build.as_os_str()])?;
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
        let manifest = CefManifest(self.0.clone());
        let cef_commit = manifest.value("cef_commit")?;
        let chromium_version = manifest.value("chromium_version")?;
        let depot_commit = manifest.value("depot_tools_commit")?;
        let expected = manifest.value("artifact_sha256")?;
        if expected.is_empty() && !self.0.env_eq("CEF_ALLOW_UNPINNED", "1") {
            return Err("CEF sources require a published archive checksum".into());
        }
        if !expected.is_empty()
            && (expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err("Invalid CEF archive checksum".into());
        }
        Ok((
            build,
            dist,
            cef_commit,
            chromium_version,
            depot_commit,
            expected,
        ))
    }
}

struct CefSourceSync(Native);

impl CefSourceSync {
    fn sync(
        &self,
        build: &Path,
        automate: &Path,
        depot: &Path,
        cef_commit: &str,
        chromium_version: &str,
    ) -> Result<(PathBuf, Vec<OsString>)> {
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
        if self.0.env_eq("CEF_RESUME", "1") {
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
            NativeCargo(self.0.clone()).tool(OsStr::new("python3"), &args)?;
        }
        let sync_marker = build.join(format!(".gclient-{chromium_version}"));
        let cef_patch = self
            .0
            .checkout
            .root
            .join("cef/patches/cef-safe-storage.patch");
        let chromium_patch = self
            .0
            .checkout
            .root
            .join("cef/patches/chromium-safe-storage.patch");
        let depot_git = DepotGit(self.0.clone());
        if !sync_marker.is_file() {
            depot_git.patch(&cef, &cef_patch, true)?;
            depot_git.patch(&source, &chromium_patch, true)?;
            depot_git.git_at(
                &source,
                &[
                    "config",
                    "--replace-all",
                    "remote.origin.fetch",
                    &format!("+refs/tags/{chromium_version}:refs/tags/{chromium_version}"),
                ],
            )?;
            let mut command = self.0.env_command("gclient", &build.join("chromium"));
            command
                .args([
                    "sync",
                    "--nohooks",
                    "--no-history",
                    "--shallow",
                    "--revision",
                ])
                .arg(format!("src@refs/tags/{chromium_version}"));
            Execution::new(command).run()?;
            AtomicFile::write(sync_marker, b"")?;
        }
        let hooks_marker = build.join(format!(".gclient-hooks-{chromium_version}"));
        if !hooks_marker.is_file() {
            let mut command = self.0.env_command("gclient", &build.join("chromium"));
            command.arg("runhooks");
            Execution::new(command).run()?;
            AtomicFile::write(hooks_marker, b"")?;
        }
        CefPatches(self.0.clone()).apply(
            &source,
            &cef,
            depot,
            chromium_version,
            &cef_patch,
            &chromium_patch,
        )?;
        Ok((cef, common))
    }
}

struct CefPatches(Native);

impl CefPatches {
    fn apply(
        &self,
        source: &Path,
        cef: &Path,
        depot: &Path,
        chromium_version: &str,
        cef_patch: &Path,
        chromium_patch: &Path,
    ) -> Result<()> {
        let cargo = NativeCargo(self.0.clone());
        cargo.tool(
            OsStr::new("python3"),
            &[
                source.join("build/util/lastchange.py").into_os_string(),
                "-o".into(),
                source.join("build/util/LASTCHANGE").into_os_string(),
            ],
        )?;
        cargo.tool(
            OsStr::new("python3"),
            &[
                source.join("tools/update_pgo_profiles.py").into_os_string(),
                "--target".into(),
                "mac-arm".into(),
                "update".into(),
                "--gs-url-base=chromium-optimization-profiles/pgo_profiles".into(),
            ],
        )?;
        cargo.tool(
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
        )?;
        let compatibility = BoundedFile::read_following_symlinks_to_string(
            cef.join("CHROMIUM_BUILD_COMPATIBILITY.txt"),
            MAX_CEF_TEXT_BYTES,
        )?;
        if !compatibility.lines().any(|line| {
            line.contains("chromium_checkout")
                && line.contains(&format!("refs/tags/{chromium_version}"))
        }) {
            return Err("CEF and Chromium source revisions disagree".into());
        }
        let depot_git = DepotGit(self.0.clone());
        depot_git.patch(cef, cef_patch, false)?;
        depot_git.patch(source, chromium_patch, false)?;
        depot_git.git_at(
            cef,
            &[
                "diff",
                "--check",
                "--",
                "BUILD.gn",
                "libcef/common/base_impl.cc",
            ],
        )?;
        depot_git.git_at(
            source,
            &[
                "diff",
                "--check",
                "--",
                "chrome/browser/browser_process_impl.cc",
                "components/os_crypt/async/browser/keychain_key_provider.h",
                "components/os_crypt/async/browser/keychain_key_provider.mm",
            ],
        )
    }
}
