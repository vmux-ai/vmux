use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use vmux_path::BoundedFile;

use super::super::tailwind::NativeTailwind;
use super::super::{
    Native, NativeChecksum, NativeEnvRequired, NativeEnvValue, NativeRun, NativeText,
};
use super::{BinaryInstaller, DownloadedTool, MAX_TOOL_TEXT_BYTES, ToolInstalled, ToolVersion};
use crate::Result;
use crate::environment::EnvVar;
use crate::fs_jobs::ReadMetadata;
use crate::platform::{ExecutableFile, Host};
use crate::temporary::Temporary;

pub(crate) struct DioxusInstaller;

impl TryFrom<(&Native, &str)> for DioxusInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, platform): (&Native, &str)) -> Result<Self> {
        DioxusBinary::try_from(native.clone())?;
        let targets: &[&str] = match platform {
            "ios" => &[
                "aarch64-apple-ios",
                "aarch64-apple-ios-sim",
                "x86_64-apple-ios",
            ],
            "android" => &[
                "aarch64-linux-android",
                "armv7-linux-androideabi",
                "i686-linux-android",
                "x86_64-linux-android",
            ],
            "web" => &["wasm32-unknown-unknown"],
            _ => return Err("Unsupported Dioxus platform".into()),
        };
        let rustup = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "RUSTUP_BIN",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("rustup"));
        let installed = NativeText::try_from((
            native,
            rustup.as_os_str(),
            [
                OsStr::new("target"),
                OsStr::new("list"),
                OsStr::new("--installed"),
            ]
            .as_slice(),
        ))?
        .0;
        for target in targets {
            if !installed.lines().any(|line| line == *target) {
                NativeRun::try_from((
                    native,
                    rustup.as_os_str(),
                    [OsStr::new("target"), OsStr::new("add"), OsStr::new(target)].as_slice(),
                ))?;
            }
        }
        if platform == "android" {
            NativeEnvRequired::try_from((native, "ANDROID_HOME"))?;
            NativeEnvRequired::try_from((native, "ANDROID_NDK_HOME"))?;
            NativeText::try_from((
                native,
                OsStr::new("java"),
                [OsStr::new("--version")].as_slice(),
            ))?;
        }
        Ok(Self)
    }
}

pub(crate) struct DioxusBinary;

impl TryFrom<Native> for DioxusBinary {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: Native) -> Result<Self> {
        let version = ToolVersion::try_from((&native, "DIOXUS_CLI_VERSION"))?.0;
        let binary = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "DX_BIN",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("dx"));
        if ToolInstalled::from((&native, binary.as_os_str(), version.as_str())).0 {
            return Ok(Self);
        }
        let default_dir = BinaryInstaller::try_from(&native)?
            .0
            .join("dioxus")
            .join(&version);
        let directory = PathBuf::from(
            EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "DIOXUS_CLI_INSTALL_DIR",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| default_dir.into_os_string()),
        );
        let destination = directory.join("dx");
        if ToolInstalled::from((&native, destination.as_os_str(), version.as_str())).0 {
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("DX_BIN").into(), (destination.as_os_str()).into());
            BinaryInstaller::try_from((&native, destination.as_path()))?;
            return Ok(Self);
        }
        let asset = Host::DIOXUS_RELEASE_ASSET;
        let temporary = Temporary::try_from((&env::temp_dir(), "vmux-dioxus"))?;
        let archive = temporary.path.join(asset);
        let checksums = temporary.path.join("checksums");
        let base = format!("https://github.com/DioxusLabs/dioxus/releases/download/v{version}");
        let archive_url = format!("{base}/{asset}");
        let checksum_url = format!("{base}/{}.sha256", asset.trim_end_matches(".tar.gz"));
        DownloadedTool::try_from((&native, archive_url.as_str(), archive.as_path()))?;
        DownloadedTool::try_from((&native, checksum_url.as_str(), checksums.as_path()))?;
        let source =
            BoundedFile::read_following_symlinks_to_string(checksums, MAX_TOOL_TEXT_BYTES)?;
        let expected = source
            .lines()
            .find_map(|line| {
                let (hash, name) = line.split_once("  ")?;
                if name == asset { Some(hash) } else { None }
            })
            .ok_or("Published Dioxus checksum is missing")?;
        if NativeChecksum::try_from(archive.as_path())?.0 != expected {
            return Err("Dioxus CLI checksum mismatch".into());
        }
        NativeRun::try_from((
            &native,
            OsStr::new("tar"),
            [
                OsStr::new("-xzf"),
                archive.as_os_str(),
                OsStr::new("-C"),
                temporary.path.as_os_str(),
            ]
            .as_slice(),
        ))?;
        let extracted = temporary.path.join("dx");
        BinaryInstaller::try_from((
            &native,
            extracted.as_path(),
            destination.as_path(),
            version.as_str(),
            "--version",
        ))?;
        if !ToolInstalled::from((&native, destination.as_os_str(), version.as_str())).0 {
            return Err("Installed Dioxus version does not match the pin".into());
        }
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("DX_BIN").into(), (destination.as_os_str()).into());
        BinaryInstaller::try_from((&native, destination.as_path()))?;
        Ok(Self)
    }
}

pub(crate) struct TailwindInstaller;

impl TryFrom<&Native> for TailwindInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let tailwind = NativeTailwind(native.clone());
        let version = ToolVersion::try_from((native, "TAILWINDCSS_VERSION"))
            .map(|value| value.0)
            .unwrap_or_else(|_| "4.2.4".into());
        let mut binary = Option::<OsString>::from(&tailwind);
        if binary.is_none()
            && let Some(path_env) = NativeEnvValue::from((native, "PATH")).0
        {
            for directory in env::split_paths(&path_env) {
                let candidate = directory.join("tailwindcss");
                if ReadMetadata::try_from(candidate.clone()).is_ok_and(|metadata| {
                    metadata.0.is_file() && ExecutableFile::from(&metadata.0).0
                }) {
                    binary = Some(candidate.into_os_string());
                    break;
                }
            }
        }
        let binary = binary.unwrap_or_else(|| OsString::from("tailwindcss"));
        if ToolInstalled::from((native, binary.as_os_str(), version.as_str(), "--help")).0 {
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("TAILWINDCSS_BIN").into(), binary.clone());
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("TAILWINDCSS").into(), binary);
            return Ok(Self);
        }
        let default_dir = BinaryInstaller::try_from(native)?
            .0
            .join("tailwind")
            .join(&version);
        let directory = PathBuf::from(
            EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "TAILWINDCSS_INSTALL_DIR",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| default_dir.into_os_string()),
        );
        let destination = directory.join("tailwindcss");
        if ToolInstalled::from((native, destination.as_os_str(), version.as_str(), "--help")).0 {
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("TAILWINDCSS_BIN").into(), (destination.as_os_str()).into());
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("TAILWINDCSS").into(), (destination.as_os_str()).into());
            BinaryInstaller::try_from((native, destination.as_path()))?;
            return Ok(Self);
        }
        let platform = Host::TAILWIND_PLATFORM;
        let temporary = Temporary::try_from((&env::temp_dir(), "vmux-tailwind"))?;
        let downloaded = temporary.path.join("tailwindcss");
        let url = format!(
            "https://github.com/tailwindlabs/tailwindcss/releases/download/v{version}/tailwindcss-{platform}"
        );
        DownloadedTool::try_from((native, url.as_str(), downloaded.as_path()))?;
        BinaryInstaller::try_from((
            native,
            downloaded.as_path(),
            destination.as_path(),
            version.as_str(),
            "--help",
        ))?;
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("TAILWINDCSS_BIN").into(), (destination.as_os_str()).into());
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("TAILWINDCSS").into(), (destination.as_os_str()).into());
        BinaryInstaller::try_from((native, destination.as_path()))?;
        Ok(Self)
    }
}
