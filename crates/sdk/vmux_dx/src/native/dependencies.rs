use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;

pub(crate) use doctor::Doctor;
pub(crate) use toolchains::{DioxusBinary, DioxusInstaller, TailwindInstaller};
use vmux_path::BoundedFile;

use super::cef::CefInstaller;
use super::{Native, NativeCommand};
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::{CreateDirAll, OpenAppend, Rename};
use crate::platform::Host;
use crate::project_config::DxProjectConfig;
use crate::temporary::Temporary;

mod doctor;
mod toolchains;

const MAX_TOOL_TEXT_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct ToolVersion(pub(super) String);

impl TryFrom<(&Native, &str)> for ToolVersion {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, key): (&Native, &str)) -> Result<Self> {
        let source = BoundedFile::read_following_symlinks_to_string(
            native.checkout.root.join("tool-versions.env"),
            MAX_TOOL_TEXT_BYTES,
        )?;
        for line in source.lines() {
            let Some((entry_key, value)) = line.split_once('=') else {
                continue;
            };
            if entry_key == key {
                return Ok(Self(value.trim_matches('"').into()));
            }
        }
        Err(format!("Missing tool version: {key}").into())
    }
}

pub(super) struct ToolInstalled(pub(super) bool);

impl From<(&Native, &OsStr, &str)> for ToolInstalled {
    fn from((native, program, version): (&Native, &OsStr, &str)) -> Self {
        Self::from((native, program, version, "--version"))
    }
}

impl From<(&Native, &OsStr, &str, &str)> for ToolInstalled {
    fn from((native, program, version, option): (&Native, &OsStr, &str, &str)) -> Self {
        let mut command = native.command(program);
        command.arg(option).env("NO_COLOR", "1");
        let output = Execution::new(command).output_any(None);
        let installed = match output {
            Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .chain(String::from_utf8_lossy(&output.stderr).split_whitespace())
                .any(|word| word.trim_start_matches('v') == version),
            _ => false,
        };
        Self(installed)
    }
}

pub(crate) struct ToolProbe(pub(crate) Native);

impl ToolProbe {
    pub(crate) fn download(&self, url: &str, path: &Path) -> Result<()> {
        let mut command = self.0.command("curl");
        command
            .args([
                "--retry",
                "5",
                "--retry-delay",
                "2",
                "--retry-max-time",
                "120",
                "-fsSL",
                "-o",
            ])
            .arg(path)
            .arg(url);
        Execution::new(command).run()
    }

    pub(crate) fn tool_path(&self, key: &str, default: &str) -> OsString {
        self.0.get(key, default)
    }
}

pub(super) struct BinaryInstaller(pub(super) PathBuf);

impl TryFrom<(&Native, &Path, &Path, &str, &str)> for BinaryInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (native, source, destination, version, probe): (&Native, &Path, &Path, &str, &str),
    ) -> Result<Self> {
        let directory = destination
            .parent()
            .ok_or("Missing binary destination parent")?;
        CreateDirAll::try_from(directory.to_path_buf())?;
        let temporary = Temporary::create(directory, ".vmux-tool")?;
        let binary = temporary.path().join("binary");
        NativeCommand(native.clone()).copy(source, &binary)?;
        crate::platform::PermissionsModeSet::try_from((binary.as_ref(), 0o755))
            .map(|value| value.0)?;
        if !ToolInstalled::from((native, binary.as_os_str(), version, probe)).0 {
            let mut command = native.command(&binary);
            command.arg(probe);
            let output = Execution::new(command).output_any(None)?;
            let stdout = String::from_utf8_lossy(&output.stdout)
                .chars()
                .take(1024)
                .collect::<String>();
            let stderr = String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(1024)
                .collect::<String>();
            return Err(format!(
                "Downloaded tool did not match pin {version}: probe {probe} exited {}; stdout={stdout:?}; stderr={stderr:?}",
                output.status
            )
            .into());
        }
        Rename::try_from((binary, destination.to_path_buf()))?;
        let _ = crate::platform::QuarantineCleared::from((
            &native.env_snapshot(),
            native.checkout.root.as_path(),
            destination,
        ));
        Ok(Self(destination.to_path_buf()))
    }
}

impl TryFrom<&Native> for BinaryInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let home = native.home()?;
        let xdg_cache = native.env_get("XDG_CACHE_HOME").map(PathBuf::from);
        Ok(Self(
            crate::platform::ToolCacheDir::from((home.as_path(), xdg_cache.as_deref())).0,
        ))
    }
}

impl TryFrom<(&Native, &Path)> for BinaryInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, executable): (&Native, &Path)) -> Result<Self> {
        if let Some(path) = native.env_get("GITHUB_PATH") {
            let parent = executable.parent().ok_or("Missing tool directory")?;
            let value = parent.to_string_lossy();
            if value.contains(['\r', '\n']) {
                return Err("CI tool path must be a single line".into());
            }
            writeln!(OpenAppend::try_from(PathBuf::from(path))?.0, "{value}")?;
        }
        Ok(Self(executable.to_path_buf()))
    }
}

pub(crate) struct NativeDependencies(pub(crate) Native);

impl NativeDependencies {
    pub(crate) fn ensure_native(&self) -> Result<()> {
        let command = NativeCommand(self.0.clone());
        let flag = [OsStr::new("--version")];
        command.text(self.0.get("CARGO_BIN", "cargo"), &flag)?;
        command.text(self.0.get("RUSTUP_BIN", "rustup"), &flag)?;
        let config = DxProjectConfig::load(&self.0.checkout.root).ok();
        let has_cef = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref())
            .and_then(|p| p.cef.as_ref())
            .is_some();
        if !has_cef {
            return Ok(());
        }
        if Host::IS_MACOS {
            CefInstaller(self.0.clone()).install()?;
        } else if !self
            .0
            .home()?
            .join(".local/share/Chromium Embedded Framework.framework")
            .is_dir()
        {
            return Err("CEF framework missing; run vmux internal install-cef".into());
        }
        Ok(())
    }

    pub(crate) fn package_tools(&self) -> Result<()> {
        let packager = self.0.get("CARGO_PACKAGER_BIN", "cargo-packager");
        let version = ToolVersion::try_from((&self.0, "CARGO_PACKAGER_VERSION"))?.0;
        if !ToolInstalled::from((&self.0, packager.as_os_str(), version.as_str())).0 {
            let mut command = self.0.command(self.0.get("CARGO_BIN", "cargo"));
            command
                .args(["install", "--path"])
                .arg(self.0.checkout.root.join("patches/cargo-packager"))
                .args(["--locked", "--force"]);
            Execution::new(command).run()?;
        }
        let config = DxProjectConfig::load(&self.0.checkout.root).ok();
        if let Some(cef) = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref())
            .and_then(|p| p.cef.as_ref())
        {
            let bundle = self.0.get(&cef.bundle_tool_env, &cef.bundle_tool);
            let version = ToolVersion::try_from((&self.0, cef.bundle_tool_version_key.as_str()))?.0;
            if !ToolInstalled::from((&self.0, bundle.as_os_str(), version.as_str())).0 {
                let mut command = self.0.command(self.0.get("CARGO_BIN", "cargo"));
                command
                    .args(["install", &cef.bundle_tool, "--locked", "--version"])
                    .arg(version);
                Execution::new(command).run()?;
            }
        }
        Ok(())
    }

    pub(crate) fn binaryen(&self) -> Result<()> {
        let probe = ToolProbe(self.0.clone());
        let version = ToolVersion::try_from((&self.0, "BINARYEN_VERSION"))?.0;
        let home = self.0.home()?;
        let xdg_data = self.0.env_get("XDG_DATA_HOME").map(PathBuf::from);
        let base = crate::platform::BinaryenHomeDir::from((home.as_path(), xdg_data.as_deref())).0;
        let directory = PathBuf::from(self.0.get("DX_HOME", base))
            .join("tools")
            .join(format!("binaryen-{version}"));
        let wasm_opt = directory.join("bin/wasm-opt");
        if ToolInstalled::from((&self.0, wasm_opt.as_os_str(), version.as_str())).0 {
            return Ok(());
        }
        let architecture = Host::BINARYEN_ARCHITECTURE;
        let temporary = Temporary::create(&env::temp_dir(), "vmux-binaryen")?;
        let archive = temporary.path().join("binaryen.tar.gz");
        let url = format!(
            "https://github.com/WebAssembly/binaryen/releases/download/version_{version}/binaryen-version_{version}-{architecture}.tar.gz"
        );
        probe.download(&url, &archive)?;
        CreateDirAll::try_from(directory.clone())?;
        NativeCommand(self.0.clone()).run(
            "tar",
            &[
                OsStr::new("-xzf"),
                archive.as_os_str(),
                OsStr::new("--strip-components"),
                OsStr::new("1"),
                OsStr::new("-C"),
                directory.as_os_str(),
            ],
        )?;
        Ok(())
    }
}

pub(crate) struct CargoEnvironment(pub(crate) Native);

impl CargoEnvironment {
    pub(crate) fn configure(&self) -> Result<()> {
        self.0.env_set(
            "VMUX_TARGET_LOCK_TARGET",
            self.0.checkout.target.as_os_str(),
        );
        self.0
            .env_set("VMUX_TARGET_LOCK_OWNER_PID", process::id().to_string());
        self.0.env_set(
            "VMUX_BUILD_STORAGE_TARGET",
            self.0.checkout.target.as_os_str(),
        );
        self.0
            .env_set("VMUX_BUILD_STORAGE_ROOT", self.0.checkout.root.as_os_str());
        self.0
            .env_set("VMUX_DX_BIN", env::current_exe()?.as_os_str());
        if let Some(binary) = self
            .0
            .env_get("TAILWINDCSS_BIN")
            .filter(|value| !value.is_empty())
        {
            self.0.env_set("TAILWINDCSS", binary);
        } else if let Some(binary) = self
            .0
            .env_get("TAILWINDCSS")
            .filter(|value| !value.is_empty())
        {
            self.0.env_set("TAILWINDCSS_BIN", binary);
        }
        let cache = match self.0.env_get("VMUX_CEF_SDK_CACHE") {
            Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
            _ if !self.0.env_eq("CI", "true") => {
                let home = self.0.home()?;
                let xdg_cache = self.0.env_get("XDG_CACHE_HOME").map(PathBuf::from);
                Some(
                    crate::platform::CefSdkCacheDir::from((home.as_path(), xdg_cache.as_deref())).0,
                )
            }
            _ => None,
        };
        self.0.env_remove("CEF_PATH");
        if let Some(cache) = cache {
            CreateDirAll::try_from(cache.clone())?;
            self.0.env_set("CEF_PATH", cache.as_os_str());
        }
        if self.0.env_eq("VMUX_BUILD_PROFILE", "dev") && !self.0.env_present("CARGO_INCREMENTAL") {
            self.0.env_set("CARGO_INCREMENTAL", "1");
        }
        let mut probe = self.0.command("sccache");
        probe.arg("--version");
        if !self.0.env_eq("VMUX_DISABLE_SCCACHE", "1")
            && Execution::new(probe)
                .output_any(None)
                .is_ok_and(|output| output.status.success())
        {
            let rustc = self.0.get("RUSTC", "rustc");
            let mut probe = self.0.command("sccache");
            probe.arg(&rustc).arg("-vV");
            if Execution::new(probe)
                .output_any(None)
                .is_ok_and(|output| output.status.success())
            {
                for name in ["CMAKE_C_COMPILER_LAUNCHER", "CMAKE_CXX_COMPILER_LAUNCHER"] {
                    if !self.0.env_present(name) {
                        self.0.env_set(name, "sccache");
                    }
                }
                if !self.0.env_eq("CI", "true")
                    && !self.0.env_present("RUSTC_WRAPPER")
                    && !self.0.env_eq("CARGO_INCREMENTAL", "1")
                {
                    self.0.env_set("RUSTC_WRAPPER", "sccache");
                }
            }
        }
        Ok(())
    }
}
