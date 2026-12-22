use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use vmux_path::BoundedFile;

use super::super::tailwind::NativeTailwind;
use super::super::{Native, NativeCommand};
use super::{BinaryInstaller, MAX_TOOL_TEXT_BYTES, ToolProbe};
use crate::Result;
use crate::platform::{DxPlatform, Host};
use crate::temporary::Temporary;

pub(crate) struct DioxusInstaller(pub(crate) Native);

impl DioxusInstaller {
    pub(crate) fn dioxus(&self, platform: &str) -> Result<()> {
        DioxusBinary(self.0.clone()).install()?;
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

pub(crate) struct DioxusBinary(pub(crate) Native);

impl DioxusBinary {
    pub(crate) fn install(&self) -> Result<()> {
        let probe = ToolProbe(self.0.clone());
        let installer = BinaryInstaller(self.0.clone());
        let version = probe.version("DIOXUS_CLI_VERSION")?;
        let binary = self.0.get("DX_BIN", "dx");
        if probe.installed(&binary, &version) {
            return Ok(());
        }
        let directory = PathBuf::from(self.0.get(
            "DIOXUS_CLI_INSTALL_DIR",
            installer.tool_cache()?.join("dioxus").join(&version),
        ));
        let destination = directory.join("dx");
        if probe.installed(destination.as_os_str(), &version) {
            self.0.env_set("DX_BIN", destination.as_os_str());
            installer.expose_tool(&destination)?;
            return Ok(());
        }
        let asset = Host::dioxus_release_asset();
        let temporary = Temporary::create(&std::env::temp_dir(), "vmux-dioxus")?;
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
        let command = NativeCommand(self.0.clone());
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
        installer.install(
            &temporary.path().join("dx"),
            &destination,
            &version,
            "--version",
        )?;
        if !probe.installed(destination.as_os_str(), &version) {
            return Err("Installed Dioxus version does not match the pin".into());
        }
        self.0.env_set("DX_BIN", destination.as_os_str());
        installer.expose_tool(&destination)?;
        Ok(())
    }
}

pub(crate) struct TailwindInstaller(pub(crate) Native);

impl TailwindInstaller {
    pub(crate) fn install(&self) -> Result<()> {
        let probe = ToolProbe(self.0.clone());
        let installer = BinaryInstaller(self.0.clone());
        let tailwind = NativeTailwind(self.0.clone());
        let version = probe
            .version("TAILWINDCSS_VERSION")
            .unwrap_or_else(|_| "4.2.4".into());
        let binary = tailwind
            .configured()
            .or_else(|| {
                tailwind
                    .find_in_path("tailwindcss")
                    .map(PathBuf::into_os_string)
            })
            .unwrap_or_else(|| OsString::from("tailwindcss"));
        if probe.installed_with(&binary, &version, "--help") {
            self.0.env_set("TAILWINDCSS_BIN", binary.clone());
            self.0.env_set("TAILWINDCSS", binary);
            return Ok(());
        }
        let directory = PathBuf::from(self.0.get(
            "TAILWINDCSS_INSTALL_DIR",
            installer.tool_cache()?.join("tailwind").join(&version),
        ));
        let destination = directory.join("tailwindcss");
        if probe.installed_with(destination.as_os_str(), &version, "--help") {
            self.0.env_set("TAILWINDCSS_BIN", destination.as_os_str());
            self.0.env_set("TAILWINDCSS", destination.as_os_str());
            installer.expose_tool(&destination)?;
            return Ok(());
        }
        let platform = Host::tailwind_platform();
        let temporary = Temporary::create(&std::env::temp_dir(), "vmux-tailwind")?;
        let downloaded = temporary.path().join("tailwindcss");
        probe.download(
            &format!("https://github.com/tailwindlabs/tailwindcss/releases/download/v{version}/tailwindcss-{platform}"),
            &downloaded,
        )?;
        installer.install(&downloaded, &destination, &version, "--help")?;
        self.0.env_set("TAILWINDCSS_BIN", destination.as_os_str());
        self.0.env_set("TAILWINDCSS", destination.as_os_str());
        installer.expose_tool(&destination)?;
        Ok(())
    }
}
