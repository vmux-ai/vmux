use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

use vmux_path::AtomicPublication;

use super::super::cef::{CefManifest, CefManifestValue};
use super::super::{Native, NativeChecksum, NativeEnvValue, NativeRun, NativeText};
use crate::Result;
use crate::environment::CommandSpec;
use crate::execution::Execution;
use crate::fs_jobs::{OpenAppend, ReadDir};
use crate::temporary::Temporary;
use std::process::Command;

const ARCHIVE_SCRIPT: &str = r#"import gzip, pathlib, sys, tarfile
source = pathlib.Path(sys.argv[1])
destination = pathlib.Path(sys.argv[2])
root = source.parent
paths = [source] + sorted(source.rglob("*"), key=lambda path: path.relative_to(root).as_posix())
with destination.open("wb") as output:
    with gzip.GzipFile(filename="", mode="wb", fileobj=output, compresslevel=9, mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w", format=tarfile.PAX_FORMAT) as archive:
            for path in paths:
                info = archive.gettarinfo(str(path), path.relative_to(root).as_posix())
                info.uid = info.gid = info.mtime = 0
                info.uname = info.gname = ""
                info.mode = 0o755 if info.isdir() else 0o777 if info.issym() else 0o755 if info.mode & 0o111 else 0o644
                if info.isfile():
                    with path.open("rb") as file:
                        archive.addfile(info, file)
                else:
                    archive.addfile(info)
"#;

pub(super) struct CefDistributionInput<'a> {
    pub(super) native: &'a Native,
    pub(super) cef: &'a Path,
    pub(super) dist: &'a Path,
    pub(super) old_path: &'a OsStr,
    pub(super) cef_commit: &'a str,
    pub(super) chromium_version: &'a str,
    pub(super) depot_commit: &'a str,
    pub(super) expected: &'a str,
}

pub(super) struct CefDistribution;

impl TryFrom<CefDistributionInput<'_>> for CefDistribution {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(input: CefDistributionInput<'_>) -> Result<Self> {
        let mut archives: Vec<_> = ReadDir::try_from(input.cef.join("binary_distrib"))?
            .0
            .into_iter()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let name = path.file_name()?.to_string_lossy();
                (name.starts_with("cef_binary_") && name.ends_with("_macosarm64_minimal.tar.bz2"))
                    .then_some(path)
            })
            .collect();
        archives.sort();
        let archive = archives
            .last()
            .ok_or("CEF produced no minimal distribution")?;
        let extracted = Temporary::try_from((&env::temp_dir(), "vmux-cef-distribution"))?;
        let tar_args = [
            OsStr::new("-xjf"),
            archive.as_os_str(),
            OsStr::new("-C"),
            extracted.path.as_os_str(),
        ];
        NativeRun::try_from((input.native, OsStr::new("tar"), tar_args.as_slice()))?;
        let framework = ReadDir::try_from(extracted.path.to_path_buf())?
            .0
            .into_iter()
            .filter_map(|entry| {
                let path = entry
                    .ok()?
                    .path()
                    .join("Release/Chromium Embedded Framework.framework");
                path.is_dir().then_some(path)
            })
            .next()
            .ok_or("CEF distribution has no release framework")?;
        CefManifest::try_from((input.native, framework.as_path()))?;
        let native = input.native;
        let mut command = {
            let mut env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
            env.values.insert("PATH".into(), input.old_path.into());
            Command::from(CommandSpec(
                &*env,
                "/usr/bin/python3",
                &native.checkout.root,
            ))
        };
        let name = CefManifestValue::try_from((input.native, "artifact_name"))?.0;
        let artifact = input.dist.join(&name);
        command.args([
            OsStr::new("-c"),
            OsStr::new(ARCHIVE_SCRIPT),
            framework.as_os_str(),
            artifact.as_os_str(),
        ]);
        <()>::try_from(Execution::from(command))?;
        let checksum = NativeChecksum::try_from(artifact.as_path())?.0;
        if !input.expected.is_empty() && checksum != input.expected {
            return Err("CEF archive checksum differs from the pinned artifact".into());
        }
        let sha_path = artifact.with_extension("gz.sha256");
        AtomicPublication::from((
            sha_path.as_path(),
            format!("{checksum}  {name}\n").as_bytes(),
        ))
        .result?;
        let git_args = [OsStr::new("rev-parse"), OsStr::new("HEAD")];
        let repository_commit =
            NativeText::try_from((input.native, OsStr::new("git"), git_args.as_slice()))?.0;
        let xcode_args = [OsStr::new("-version")];
        let xcode = NativeText::try_from((
            input.native,
            OsStr::new("xcodebuild"),
            xcode_args.as_slice(),
        ))?
        .0;
        let metadata = serde_json::json!({
            "cef_version": CefManifestValue::try_from((input.native, "cef_version"))?.0,
            "cef_commit": input.cef_commit, "chromium_version": input.chromium_version,
            "depot_tools_commit": input.depot_commit,
            "patch_revision": CefManifestValue::try_from((input.native, "patch_revision"))?.0.parse::<u64>()?,
            "artifact_sha256": checksum, "repository_commit": repository_commit.trim(),
            "xcode": xcode.replace('\n', " "),
        });
        let metadata_path = artifact.with_extension("gz.metadata.json");
        AtomicPublication::from((
            metadata_path.as_path(),
            serde_json::to_vec_pretty(&metadata)?.as_slice(),
        ))
        .result?;
        if let Some(path) = NativeEnvValue::from((input.native, "GITHUB_OUTPUT")).0 {
            writeln!(
                OpenAppend::try_from(PathBuf::from(path))?.0,
                "artifact={}\nchecksum={checksum}\nchecksum_file={}\nmetadata={}",
                artifact.display(),
                sha_path.display(),
                metadata_path.display()
            )?;
        }
        Ok(Self)
    }
}
