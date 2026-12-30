use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;

pub(crate) use doctor::Doctor;
pub(crate) use toolchains::{DioxusBinary, DioxusInstaller, TailwindInstaller};
use vmux_path::BoundedFile;

use super::cef::CefInstaller;
use super::{
    Native, NativeCopy, NativeEnvEq, NativeEnvPresent, NativeEnvValue, NativeHome, NativeRun,
    NativeText,
};
use crate::Result;
use crate::environment::Environment;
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

pub(crate) struct DownloadedTool;

impl TryFrom<(&Native, &str, &Path)> for DownloadedTool {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, url, path): (&Native, &str, &Path)) -> Result<Self> {
        let mut command = native.command("curl");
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
        Execution::new(command).run()?;
        Ok(Self)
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
        NativeCopy::try_from((source, binary.as_path()))?;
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
            &Environment::from(native),
            native.checkout.root.as_path(),
            destination,
        ));
        Ok(Self(destination.to_path_buf()))
    }
}

impl TryFrom<&Native> for BinaryInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let home = NativeHome::try_from(native)?.0;
        let xdg_cache = NativeEnvValue::from((native, "XDG_CACHE_HOME"))
            .0
            .map(PathBuf::from);
        Ok(Self(
            crate::platform::ToolCacheDir::from((home.as_path(), xdg_cache.as_deref())).0,
        ))
    }
}

impl TryFrom<(&Native, &Path)> for BinaryInstaller {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, executable): (&Native, &Path)) -> Result<Self> {
        if let Some(path) = NativeEnvValue::from((native, "GITHUB_PATH")).0 {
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

pub(crate) struct EnsuredNativeTools;

impl TryFrom<&Native> for EnsuredNativeTools {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let flag = [OsStr::new("--version")];
        let cargo_bin = native.get("CARGO_BIN", "cargo");
        let rustup_bin = native.get("RUSTUP_BIN", "rustup");
        NativeText::try_from((native, cargo_bin.as_os_str(), flag.as_slice()))?;
        NativeText::try_from((native, rustup_bin.as_os_str(), flag.as_slice()))?;
        let config = DxProjectConfig::load(&native.checkout.root).ok();
        let has_cef = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref())
            .and_then(|p| p.cef.as_ref())
            .is_some();
        if !has_cef {
            return Ok(Self);
        }
        if Host::IS_MACOS {
            CefInstaller::try_from(native)?;
        } else if !NativeHome::try_from(native)?
            .0
            .join(".local/share/Chromium Embedded Framework.framework")
            .is_dir()
        {
            return Err("CEF framework missing; run vmux internal install-cef".into());
        }
        Ok(Self)
    }
}

pub(crate) struct InstalledPackageTools;

impl TryFrom<&Native> for InstalledPackageTools {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let packager = native.get("CARGO_PACKAGER_BIN", "cargo-packager");
        let version = ToolVersion::try_from((native, "CARGO_PACKAGER_VERSION"))?.0;
        if !ToolInstalled::from((native, packager.as_os_str(), version.as_str())).0 {
            let mut command = native.command(native.get("CARGO_BIN", "cargo"));
            command
                .args(["install", "--path"])
                .arg(native.checkout.root.join("patches/cargo-packager"))
                .args(["--locked", "--force"]);
            Execution::new(command).run()?;
        }
        let config = DxProjectConfig::load(&native.checkout.root).ok();
        if let Some(cef) = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref())
            .and_then(|p| p.cef.as_ref())
        {
            let bundle = native.get(&cef.bundle_tool_env, &cef.bundle_tool);
            let version = ToolVersion::try_from((native, cef.bundle_tool_version_key.as_str()))?.0;
            if !ToolInstalled::from((native, bundle.as_os_str(), version.as_str())).0 {
                let mut command = native.command(native.get("CARGO_BIN", "cargo"));
                command
                    .args(["install", &cef.bundle_tool, "--locked", "--version"])
                    .arg(version);
                Execution::new(command).run()?;
            }
        }
        Ok(Self)
    }
}

pub(crate) struct InstalledBinaryen;

impl TryFrom<&Native> for InstalledBinaryen {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let version = ToolVersion::try_from((native, "BINARYEN_VERSION"))?.0;
        let home = NativeHome::try_from(native)?.0;
        let xdg_data = NativeEnvValue::from((native, "XDG_DATA_HOME"))
            .0
            .map(PathBuf::from);
        let base = crate::platform::BinaryenHomeDir::from((home.as_path(), xdg_data.as_deref())).0;
        let directory = PathBuf::from(native.get("DX_HOME", base))
            .join("tools")
            .join(format!("binaryen-{version}"));
        let wasm_opt = directory.join("bin/wasm-opt");
        if ToolInstalled::from((native, wasm_opt.as_os_str(), version.as_str())).0 {
            return Ok(Self);
        }
        let architecture = Host::BINARYEN_ARCHITECTURE;
        let temporary = Temporary::create(&env::temp_dir(), "vmux-binaryen")?;
        let archive = temporary.path().join("binaryen.tar.gz");
        let url = format!(
            "https://github.com/WebAssembly/binaryen/releases/download/version_{version}/binaryen-version_{version}-{architecture}.tar.gz"
        );
        DownloadedTool::try_from((native, url.as_str(), archive.as_path()))?;
        CreateDirAll::try_from(directory.clone())?;
        NativeRun::try_from((
            native,
            OsStr::new("tar"),
            [
                OsStr::new("-xzf"),
                archive.as_os_str(),
                OsStr::new("--strip-components"),
                OsStr::new("1"),
                OsStr::new("-C"),
                directory.as_os_str(),
            ]
            .as_slice(),
        ))?;
        Ok(Self)
    }
}

pub(crate) struct CargoEnvironment;

impl TryFrom<&Native> for CargoEnvironment {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        native.env_set(
            "VMUX_TARGET_LOCK_TARGET",
            native.checkout.target.as_os_str(),
        );
        native.env_set("VMUX_TARGET_LOCK_OWNER_PID", process::id().to_string());
        native.env_set(
            "VMUX_BUILD_STORAGE_TARGET",
            native.checkout.target.as_os_str(),
        );
        native.env_set("VMUX_BUILD_STORAGE_ROOT", native.checkout.root.as_os_str());
        native.env_set("VMUX_DX_BIN", env::current_exe()?.as_os_str());
        if let Some(binary) = NativeEnvValue::from((native, "TAILWINDCSS_BIN"))
            .0
            .filter(|value| !value.is_empty())
        {
            native.env_set("TAILWINDCSS", binary);
        } else if let Some(binary) = NativeEnvValue::from((native, "TAILWINDCSS"))
            .0
            .filter(|value| !value.is_empty())
        {
            native.env_set("TAILWINDCSS_BIN", binary);
        }
        let cache = match NativeEnvValue::from((native, "VMUX_CEF_SDK_CACHE")).0 {
            Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
            _ if !NativeEnvEq::from((native, "CI", "true")).0 => {
                let home = NativeHome::try_from(native)?.0;
                let xdg_cache = NativeEnvValue::from((native, "XDG_CACHE_HOME"))
                    .0
                    .map(PathBuf::from);
                Some(
                    crate::platform::CefSdkCacheDir::from((home.as_path(), xdg_cache.as_deref())).0,
                )
            }
            _ => None,
        };
        native.env_remove("CEF_PATH");
        if let Some(cache) = cache {
            CreateDirAll::try_from(cache.clone())?;
            native.env_set("CEF_PATH", cache.as_os_str());
        }
        if NativeEnvEq::from((native, "VMUX_BUILD_PROFILE", "dev")).0
            && !NativeEnvPresent::from((native, "CARGO_INCREMENTAL")).0
        {
            native.env_set("CARGO_INCREMENTAL", "1");
        }
        let mut probe = native.command("sccache");
        probe.arg("--version");
        if !NativeEnvEq::from((native, "VMUX_DISABLE_SCCACHE", "1")).0
            && Execution::new(probe)
                .output_any(None)
                .is_ok_and(|output| output.status.success())
        {
            let rustc = native.get("RUSTC", "rustc");
            let mut probe = native.command("sccache");
            probe.arg(&rustc).arg("-vV");
            if Execution::new(probe)
                .output_any(None)
                .is_ok_and(|output| output.status.success())
            {
                for name in ["CMAKE_C_COMPILER_LAUNCHER", "CMAKE_CXX_COMPILER_LAUNCHER"] {
                    if !NativeEnvPresent::from((native, name)).0 {
                        native.env_set(name, "sccache");
                    }
                }
                if !NativeEnvEq::from((native, "CI", "true")).0
                    && !NativeEnvPresent::from((native, "RUSTC_WRAPPER")).0
                    && !NativeEnvEq::from((native, "CARGO_INCREMENTAL", "1")).0
                {
                    native.env_set("RUSTC_WRAPPER", "sccache");
                }
            }
        }
        Ok(Self)
    }
}
