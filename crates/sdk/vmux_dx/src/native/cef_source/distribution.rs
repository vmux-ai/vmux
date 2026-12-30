use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

use vmux_path::AtomicFile;

use super::super::cef::{CefManifest, CefManifestValue};
use super::super::{Native, NativeChecksum, NativeEnvValue, NativeRun, NativeText};
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::{OpenAppend, ReadDir};
use crate::temporary::Temporary;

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
        let mut archives = Vec::new();
        for entry in ReadDir::try_from(input.cef.join("binary_distrib"))?.0 {
            let path = entry?.path();
            let Some(file_name) = path.file_name() else {
                continue;
            };
            let name = file_name.to_string_lossy();
            if name.starts_with("cef_binary_") && name.ends_with("_macosarm64_minimal.tar.bz2") {
                archives.push(path);
            }
        }
        archives.sort();
        let archive = archives
            .last()
            .ok_or("CEF produced no minimal distribution")?;
        let extracted = Temporary::create(&env::temp_dir(), "vmux-cef-distribution")?;
        NativeRun::try_from((
            input.native,
            OsStr::new("tar"),
            [
                OsStr::new("-xjf"),
                archive.as_os_str(),
                OsStr::new("-C"),
                extracted.path().as_os_str(),
            ]
            .as_slice(),
        ))?;
        let mut framework = None;
        for entry in ReadDir::try_from(extracted.path().to_path_buf())?.0 {
            let candidate = entry?
                .path()
                .join("Release/Chromium Embedded Framework.framework");
            if candidate.is_dir() {
                framework = Some(candidate);
                break;
            }
        }
        let framework = framework.ok_or("CEF distribution has no release framework")?;
        let manifest = CefManifest(input.native.clone());
        manifest.validate(&framework)?;
        input.native.env_set("PATH", input.old_path);
        let name = CefManifestValue::try_from((input.native, "artifact_name"))?.0;
        let artifact = input.dist.join(&name);
        let mut command = input.native.command("/usr/bin/python3");
        command
            .arg("-c")
            .arg(ARCHIVE_SCRIPT)
            .arg(&framework)
            .arg(&artifact);
        Execution::new(command).run()?;
        let checksum = NativeChecksum::try_from(artifact.as_path())?.0;
        if !input.expected.is_empty() && checksum != input.expected {
            return Err("CEF archive checksum differs from the pinned artifact".into());
        }
        AtomicFile::write(
            artifact.with_extension("gz.sha256"),
            format!("{checksum}  {name}\n").as_bytes(),
        )?;
        let repository_commit = NativeText::try_from((
            input.native,
            OsStr::new("git"),
            [OsStr::new("rev-parse"), OsStr::new("HEAD")].as_slice(),
        ))?
        .0;
        let xcode = NativeText::try_from((
            input.native,
            OsStr::new("xcodebuild"),
            [OsStr::new("-version")].as_slice(),
        ))?
        .0;
        let metadata = serde_json::json!({
            "cef_version": CefManifestValue::try_from((input.native, "cef_version"))?.0,
            "cef_commit": input.cef_commit,
            "chromium_version": input.chromium_version,
            "depot_tools_commit": input.depot_commit,
            "patch_revision": CefManifestValue::try_from((input.native, "patch_revision"))?.0.parse::<u64>()?,
            "artifact_sha256": checksum,
            "repository_commit": repository_commit.trim(),
            "xcode": xcode.replace('\n', " "),
        });
        AtomicFile::write(
            artifact.with_extension("gz.metadata.json"),
            &serde_json::to_vec_pretty(&metadata)?,
        )?;
        if let Some(path) = NativeEnvValue::from((input.native, "GITHUB_OUTPUT")).0 {
            let mut output = OpenAppend::try_from(PathBuf::from(path))?.0;
            writeln!(
                output,
                "artifact={}\nchecksum={}\nchecksum_file={}\nmetadata={}",
                artifact.display(),
                checksum,
                artifact.with_extension("gz.sha256").display(),
                artifact.with_extension("gz.metadata.json").display()
            )?;
        }
        Ok(Self)
    }
}
