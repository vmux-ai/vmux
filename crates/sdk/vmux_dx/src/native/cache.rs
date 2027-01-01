use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::str;

use vmux_path::{AtomicPublication, BoundedSymlink};

use super::dependencies::CargoEnvironment;
use super::{Native, NativeEnvEq, NativeEnvValue, NativeText};
use crate::Result;
use crate::environment::{CommandSpec, EnvVar};
use crate::execution::Execution;
use crate::fs_jobs::{
    CreateDirAll, ReadDir, ReadMetadata, ReadSymlinkMetadata, RemoveDirAll, Rename,
};
use crate::platform::Host;
use crate::target_lock::TryTargetLock;
use crate::temporary::Temporary;

const MAX_RELOCATE_FILE_BYTES: u64 = 16 * 1024 * 1024;

pub(super) struct DirectoryFiles(pub(super) Vec<PathBuf>);

impl TryFrom<&Path> for DirectoryFiles {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let mut output = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(path) = stack.pop() {
            for entry in ReadDir::try_from(path)?.0 {
                let entry = entry?;
                let name = entry.file_name();
                if matches!(
                    name.to_str(),
                    Some(".git" | ".worktrees" | ".vmux" | ".build-tools" | "target")
                ) {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    stack.push(entry.path());
                } else if kind.is_file() {
                    output.push(entry.path());
                }
            }
        }
        Ok(Self(output))
    }
}

pub(crate) struct SeedKey(pub(crate) String);

impl TryFrom<&Native> for SeedKey {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let mut paths = DirectoryFiles::try_from(native.checkout.root.as_path())?.0;
        paths.retain(|path| {
            matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("Cargo.toml" | "Cargo.lock" | "rust-toolchain" | "rust-toolchain.toml")
            ) || path
                .parent()
                .is_some_and(|parent| parent.file_name() == Some(OsStr::new(".cargo")))
                && matches!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some("config" | "config.toml")
                )
        });
        paths.sort();
        let cargo_bin = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "CARGO_BIN",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("cargo"));
        let rustc_bin = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "RUSTC",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("rustc"));
        let cargo =
            NativeText::try_from((native, cargo_bin.as_os_str(), [OsStr::new("-V")].as_slice()))?.0;
        let rustc = NativeText::try_from((
            native,
            rustc_bin.as_os_str(),
            [OsStr::new("-vV")].as_slice(),
        ))?
        .0;
        let mut input = format!("cargo={}\nrustc={}\n", cargo.trim_end(), rustc.trim_end());
        if NativeEnvEq::from((native, "VMUX_DX_PLATFORM", "web")).0 {
            input.push_str("vmux-dx-platform=web\n");
        }
        for (label, key) in [
            ("rustc-wrapper", "RUSTC_WRAPPER"),
            ("rustc-workspace-wrapper", "RUSTC_WORKSPACE_WRAPPER"),
            ("cargo-incremental", "CARGO_INCREMENTAL"),
            ("rustflags", "RUSTFLAGS"),
            ("cargo-encoded-rustflags", "CARGO_ENCODED_RUSTFLAGS"),
            ("cargo-build-target", "CARGO_BUILD_TARGET"),
            ("macosx-deployment-target", "MACOSX_DEPLOYMENT_TARGET"),
        ] {
            input.push_str(&format!(
                "{label}={}\n",
                EnvVar::from((
                    &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                    key
                ))
                .0
                .map(OsStr::to_os_string)
                .unwrap_or_else(|| OsString::from(""))
                .to_string_lossy()
            ));
        }
        for path in &paths {
            input.push_str(&format!(
                "file={}\n",
                path.strip_prefix(&native.checkout.root)?.display()
            ));
        }
        if !paths.is_empty() {
            let mut command = Command::from(CommandSpec(
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "git",
                &native.checkout.root,
            ));
            command.arg("hash-object").args(paths);
            input.push_str(str::from_utf8(
                &Output::try_from(Execution::from(command))?.stdout,
            )?);
        }
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "git",
            &native.checkout.root,
        ));
        command.args(["hash-object", "--stdin"]);
        Ok(Self(
            String::from_utf8(
                Output::try_from(Execution::from((command, input.as_bytes())))?.stdout,
            )?
            .trim()
            .into(),
        ))
    }
}

pub(crate) struct RecordedSeed;

impl TryFrom<&Native> for RecordedSeed {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        if !native.checkout.root.join(".git").exists() {
            return Ok(Self);
        }
        let key = SeedKey::try_from(native)?.0;
        let marker = native.checkout.target.join(".vmux-seed");
        if marker.is_dir() {
            RemoveDirAll::try_from(marker.clone())?;
        }
        CreateDirAll::try_from(marker.clone())?;
        AtomicPublication::from(((marker.join(key)).as_ref(), b"".as_slice())).result?;
        Ok(Self)
    }
}

struct SeedSource(Option<PathBuf>);

impl TryFrom<(&Native, &str)> for SeedSource {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, key): (&Native, &str)) -> Result<Self> {
        if let Some(source) = NativeEnvValue::from((native, "VMUX_TARGET_SEED")).0 {
            return Ok(Self(Some(PathBuf::from(source))));
        }
        let text = NativeText::try_from((
            native,
            OsStr::new("git"),
            [
                OsStr::new("worktree"),
                OsStr::new("list"),
                OsStr::new("--porcelain"),
            ]
            .as_slice(),
        ))?
        .0;
        let mut newest = None;
        for line in text.lines() {
            let Some(path) = line.strip_prefix("worktree ") else {
                continue;
            };
            let relative = native
                .checkout
                .target
                .strip_prefix(&native.checkout.root)
                .unwrap_or(Path::new("target"));
            let target = Path::new(path).join(relative);
            let marker = target.join(".vmux-seed").join(key);
            if target == native.checkout.target
                || ReadSymlinkMetadata::try_from(target.clone())
                    .is_ok_and(|metadata| metadata.0.is_symlink())
            {
                continue;
            }
            let Ok(metadata) = ReadMetadata::try_from(marker) else {
                continue;
            };
            let modified = metadata.0.modified()?;
            if newest.as_ref().is_none_or(|(time, _)| modified > *time) {
                newest = Some((modified, target));
            }
        }
        Ok(Self(newest.map(|(_, target)| target)))
    }
}

pub(crate) struct TargetSeeder;

impl TryFrom<&Native> for TargetSeeder {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        if native.checkout.target.exists()
            || NativeEnvEq::from((native, "CI", "true")).0
            || !native.checkout.root.join(".git").exists()
        {
            return Ok(Self);
        }
        CargoEnvironment::try_from(native)?;
        let key = SeedKey::try_from(native)?.0;
        let Some(source) = SeedSource::try_from((native, key.as_str()))?.0 else {
            return Ok(Self);
        };
        if !source.is_dir()
            || ReadSymlinkMetadata::try_from(source.clone())?
                .0
                .is_symlink()
        {
            return Ok(Self);
        }
        let source = source.canonicalize()?;
        if source == native.checkout.target {
            return Ok(Self);
        }
        let Some(_source_lock) =
            TryTargetLock::try_from((native.checkout.root.as_path(), source.as_path()))?.0
        else {
            println!("Compatible target seed is busy; building without seed");
            return Ok(Self);
        };
        if !source.join(".vmux-seed").join(&key).is_file() {
            return Ok(Self);
        }
        let staging = Temporary::try_from((
            native
                .checkout
                .target
                .parent()
                .ok_or("Missing target parent")?,
            ".vmux-target-seed",
        ))?;
        let clone = staging.path.join("target");
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "cp",
            &native.checkout.root,
        ));
        command.args(Host::CLONE_DIR_FLAGS);
        command.arg(&source).arg(&clone);
        <()>::try_from(Execution::from(command))?;
        TargetRelocator::try_from((
            clone.as_path(),
            source.as_path(),
            native.checkout.target.as_path(),
        ))?;
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        if native.checkout.target.exists() {
            return Err("Target appeared during seed".into());
        }
        Rename::try_from((clone, native.checkout.target.clone()))?;
        println!(
            "Seeded target: {} -> {}",
            source.display(),
            native.checkout.target.display()
        );
        Ok(Self)
    }
}

pub(crate) struct TargetRelocator;

impl TryFrom<(&Path, &Path, &Path)> for TargetRelocator {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((staging, source, destination): (&Path, &Path, &Path)) -> Result<Self> {
        let files = DirectoryFiles::try_from(staging)?.0;
        let mut prefixes = vec![source.to_string_lossy().into_owned()];
        for path in &files {
            if path.file_name() != Some(OsStr::new("CMakeCache.txt"))
                || !path.to_string_lossy().contains("cef-dll-sys-")
            {
                continue;
            }
            let text = String::try_from(BoundedSymlink(path.as_ref(), MAX_RELOCATE_FILE_BYTES))?;
            let Some(parent) = path.parent() else {
                continue;
            };
            let suffix = parent.strip_prefix(staging)?.to_string_lossy();
            for line in text.lines() {
                if let Some(directory) = line.strip_prefix("CMAKE_CACHEFILE_DIR:INTERNAL=")
                    && let Some(prefix) = directory.strip_suffix(&format!("/{suffix}"))
                    && !prefixes.iter().any(|existing| existing == prefix)
                {
                    prefixes.push(prefix.into());
                }
            }
        }
        for path in files {
            crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
            let name = path.to_string_lossy();
            if path
                .components()
                .any(|part| part.as_os_str() == "incremental")
            {
                continue;
            }
            if !name.contains("cef-dll-sys-") && !name.contains("cef_dll_sys-") {
                continue;
            }
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("json" | "cmake" | "d" | "ninja" | "txt" | "yaml")
            ) && !matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("output" | "root-output" | "stderr")
            ) {
                continue;
            }
            let Ok(mut text) =
                String::try_from(BoundedSymlink(path.as_ref(), MAX_RELOCATE_FILE_BYTES))
            else {
                continue;
            };
            for prefix in &prefixes {
                text = text.replace(prefix, &destination.to_string_lossy());
            }
            AtomicPublication::from((path.as_ref(), text.as_bytes())).result?;
        }
        let mut stack = vec![staging.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in ReadDir::try_from(dir)?.0 {
                let entry = entry?;
                if !entry.file_type()?.is_dir() {
                    continue;
                }
                if entry.file_name() == "incremental" {
                    RemoveDirAll::try_from(entry.path())?;
                } else {
                    stack.push(entry.path());
                }
            }
        }
        Ok(Self)
    }
}
