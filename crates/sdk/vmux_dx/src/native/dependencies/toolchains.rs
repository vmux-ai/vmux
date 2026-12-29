use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use vmux_path::BoundedFile;

use super::super::tailwind::NativeTailwind;
use super::super::{Native, NativeCommand};
use super::{BinaryInstaller, MAX_TOOL_TEXT_BYTES, ToolInstalled, ToolProbe, ToolVersion};
use crate::Result;
use crate::fs_jobs::ReadMetadata;
use crate::platform::{ExecutableFile, Host};
use crate::temporary::Temporary;

pub(crate) struct DioxusInstaller(pub(crate) Native);

impl DioxusInstaller {
    pub(crate) fn dioxus(&self, platform: &str) -> Result<()> {
        DioxusBinary::try_from(self.0.clone())?;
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
        let command = NativeCommand(self.0.clone());
        let installed = command.text(
            self.0.get("RUSTUP_BIN", "rustup"),
            &[
                OsStr::new("target"),
                OsStr::new("list"),
                OsStr::new("--installed"),
            ],
        )?;
        for target in targets {
            if !installed.lines().any(|line| line == *target) {
                command.run(
                    self.0.get("RUSTUP_BIN", "rustup"),
                    &[OsStr::new("target"), OsStr::new("add"), OsStr::new(target)],
                )?;
            }
        }
        if platform == "android" {
            self.0.env_required("ANDROID_HOME")?;
            self.0.env_required("ANDROID_NDK_HOME")?;
            command.text("java", &[OsStr::new("--version")])?;
        }
        Ok(())
    }
}

pub(crate) struct DioxusBinary;

impl TryFrom<Native> for DioxusBinary {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: Native) -> Result<Self> {
        let probe = ToolProbe(native.clone());
        let version = ToolVersion::try_from((&native, "DIOXUS_CLI_VERSION"))?.0;
        let binary = native.get("DX_BIN", "dx");
        if ToolInstalled::from((&native, binary.as_os_str(), version.as_str())).0 {
            return Ok(Self);
        }
        let directory = PathBuf::from(
            native.get(
                "DIOXUS_CLI_INSTALL_DIR",
                BinaryInstaller::try_from(&native)?
                    .0
                    .join("dioxus")
                    .join(&version),
            ),
        );
        let destination = directory.join("dx");
        if ToolInstalled::from((&native, destination.as_os_str(), version.as_str())).0 {
            native.env_set("DX_BIN", destination.as_os_str());
            BinaryInstaller::try_from((&native, destination.as_path()))?;
            return Ok(Self);
        }
        let asset = Host::DIOXUS_RELEASE_ASSET;
        let temporary = Temporary::create(&env::temp_dir(), "vmux-dioxus")?;
        let archive = temporary.path().join(asset);
        let checksums = temporary.path().join("checksums");
        let base = format!("https://github.com/DioxusLabs/dioxus/releases/download/v{version}");
        probe.download(&format!("{base}/{asset}"), &archive)?;
        probe.download(
            &format!("{base}/{}.sha256", asset.trim_end_matches(".tar.gz")),
            &checksums,
        )?;
        let source =
            BoundedFile::read_following_symlinks_to_string(checksums, MAX_TOOL_TEXT_BYTES)?;
        let expected = source
            .lines()
            .find_map(|line| {
                let (hash, name) = line.split_once("  ")?;
                if name == asset { Some(hash) } else { None }
            })
            .ok_or("Published Dioxus checksum is missing")?;
        let command = NativeCommand(native.clone());
        if command.checksum(&archive)? != expected {
            return Err("Dioxus CLI checksum mismatch".into());
        }
        command.run(
            "tar",
            &[
                OsStr::new("-xzf"),
                archive.as_os_str(),
                OsStr::new("-C"),
                temporary.path().as_os_str(),
            ],
        )?;
        let extracted = temporary.path().join("dx");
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
        native.env_set("DX_BIN", destination.as_os_str());
        BinaryInstaller::try_from((&native, destination.as_path()))?;
        Ok(Self)
    }
}

pub(crate) struct TailwindInstaller(pub(crate) Native);

impl TailwindInstaller {
    pub(crate) fn install(&self) -> Result<()> {
        let probe = ToolProbe(self.0.clone());
        let tailwind = NativeTailwind(self.0.clone());
        let version = ToolVersion::try_from((&self.0, "TAILWINDCSS_VERSION"))
            .map(|value| value.0)
            .unwrap_or_else(|_| "4.2.4".into());
        let mut binary = tailwind.configured();
        if binary.is_none()
            && let Some(path_env) = self.0.env_get("PATH")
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
        if ToolInstalled::from((&self.0, binary.as_os_str(), version.as_str(), "--help")).0 {
            self.0.env_set("TAILWINDCSS_BIN", binary.clone());
            self.0.env_set("TAILWINDCSS", binary);
            return Ok(());
        }
        let directory = PathBuf::from(
            self.0.get(
                "TAILWINDCSS_INSTALL_DIR",
                BinaryInstaller::try_from(&self.0)?
                    .0
                    .join("tailwind")
                    .join(&version),
            ),
        );
        let destination = directory.join("tailwindcss");
        if ToolInstalled::from((&self.0, destination.as_os_str(), version.as_str(), "--help")).0 {
            self.0.env_set("TAILWINDCSS_BIN", destination.as_os_str());
            self.0.env_set("TAILWINDCSS", destination.as_os_str());
            BinaryInstaller::try_from((&self.0, destination.as_path()))?;
            return Ok(());
        }
        let platform = Host::TAILWIND_PLATFORM;
        let temporary = Temporary::create(&env::temp_dir(), "vmux-tailwind")?;
        let downloaded = temporary.path().join("tailwindcss");
        probe.download(
            &format!("https://github.com/tailwindlabs/tailwindcss/releases/download/v{version}/tailwindcss-{platform}"),
            &downloaded,
        )?;
        BinaryInstaller::try_from((
            &self.0,
            downloaded.as_path(),
            destination.as_path(),
            version.as_str(),
            "--help",
        ))?;
        self.0.env_set("TAILWINDCSS_BIN", destination.as_os_str());
        self.0.env_set("TAILWINDCSS", destination.as_os_str());
        BinaryInstaller::try_from((&self.0, destination.as_path()))?;
        Ok(())
    }
}
