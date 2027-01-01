use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

pub(crate) use doctor::Doctor;
pub(crate) use toolchains::{DioxusBinary, DioxusInstaller, TailwindInstaller};
use vmux_path::BoundedFile;

use super::cef::CefInstaller;
use super::{Native, NativeCopy, NativeEnvEq, NativeEnvValue, NativeHome, NativeRun, NativeText};
use crate::Result;
use crate::environment::{CommandSpec, EnvPresent, EnvVar, Environment};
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
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            program,
            &native.checkout.root,
        ));
        command.arg(option).env("NO_COLOR", "1");
        let output = Output::try_from(Execution::from((command, false)));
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
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "curl",
            &native.checkout.root,
        ));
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
        <()>::try_from(Execution::from(command))?;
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
        let temporary = Temporary::try_from((directory, ".vmux-tool"))?;
        let binary = temporary.path.join("binary");
        NativeCopy::try_from((source, binary.as_path()))?;
        crate::platform::PermissionsModeSet::try_from((binary.as_ref(), 0o755))
            .map(|value| value.0)?;
        if !ToolInstalled::from((native, binary.as_os_str(), version, probe)).0 {
            let mut command = Command::from(CommandSpec(
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                &binary,
                &native.checkout.root,
            ));
            command.arg(probe);
            let output = Output::try_from(Execution::from((command, false)))?;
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
        let cargo_bin = NativeEnvValue::from((native, "CARGO_BIN"))
            .0
            .unwrap_or_else(|| OsString::from("cargo"));
        let rustup_bin = NativeEnvValue::from((native, "RUSTUP_BIN"))
            .0
            .unwrap_or_else(|| OsString::from("rustup"));
        NativeText::try_from((native, cargo_bin.as_os_str(), flag.as_slice()))?;
        NativeText::try_from((native, rustup_bin.as_os_str(), flag.as_slice()))?;
        let config = DxProjectConfig::try_from(&native.checkout.root).ok();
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
        let packager = NativeEnvValue::from((native, "CARGO_PACKAGER_BIN"))
            .0
            .unwrap_or_else(|| OsString::from("cargo-packager"));
        let version = ToolVersion::try_from((native, "CARGO_PACKAGER_VERSION"))?.0;
        if !ToolInstalled::from((native, packager.as_os_str(), version.as_str())).0 {
            let cargo_bin = NativeEnvValue::from((native, "CARGO_BIN"))
                .0
                .unwrap_or_else(|| OsString::from("cargo"));
            let mut command = Command::from(CommandSpec(
                &Environment::from(native),
                cargo_bin,
                &native.checkout.root,
            ));
            command
                .args(["install", "--path"])
                .arg(native.checkout.root.join("patches/cargo-packager"))
                .args(["--locked", "--force"]);
            <()>::try_from(Execution::from(command))?;
        }
        let config = DxProjectConfig::try_from(&native.checkout.root).ok();
        if let Some(cef) = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref())
            .and_then(|p| p.cef.as_ref())
        {
            let bundle = NativeEnvValue::from((native, cef.bundle_tool_env.as_str()))
                .0
                .unwrap_or_else(|| OsString::from(&cef.bundle_tool));
            let version = ToolVersion::try_from((native, cef.bundle_tool_version_key.as_str()))?.0;
            if !ToolInstalled::from((native, bundle.as_os_str(), version.as_str())).0 {
                let cargo_bin = NativeEnvValue::from((native, "CARGO_BIN"))
                    .0
                    .unwrap_or_else(|| OsString::from("cargo"));
                let mut command = Command::from(CommandSpec(
                    &Environment::from(native),
                    cargo_bin,
                    &native.checkout.root,
                ));
                command
                    .args(["install", &cef.bundle_tool, "--locked", "--version"])
                    .arg(version);
                <()>::try_from(Execution::from(command))?;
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
        let directory = PathBuf::from(
            NativeEnvValue::from((native, "DX_HOME"))
                .0
                .unwrap_or_else(|| base.into_os_string()),
        )
        .join("tools")
        .join(format!("binaryen-{version}"));
        let wasm_opt = directory.join("bin/wasm-opt");
        if ToolInstalled::from((native, wasm_opt.as_os_str(), version.as_str())).0 {
            return Ok(Self);
        }
        let architecture = Host::BINARYEN_ARCHITECTURE;
        let temporary = Temporary::try_from((&env::temp_dir(), "vmux-binaryen"))?;
        let archive = temporary.path.join("binaryen.tar.gz");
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
        let exe = env::current_exe()?;
        let set_env = |k: &str, v: OsString| {
            let mut env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
            env.values.insert(k.into(), v);
        };
        {
            let mut env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
            let target = native.checkout.target.as_os_str();
            let vals = &mut env.values;
            vals.insert("VMUX_TARGET_LOCK_TARGET".into(), target.into());
            vals.insert(
                "VMUX_TARGET_LOCK_OWNER_PID".into(),
                process::id().to_string().into(),
            );
            vals.insert("VMUX_BUILD_STORAGE_TARGET".into(), target.into());
            vals.insert(
                "VMUX_BUILD_STORAGE_ROOT".into(),
                native.checkout.root.as_os_str().into(),
            );
            vals.insert("VMUX_DX_BIN".into(), exe.as_os_str().into());
        }
        if let Some(binary) = NativeEnvValue::from((native, "TAILWINDCSS_BIN"))
            .0
            .filter(|value| !value.is_empty())
        {
            set_env("TAILWINDCSS", binary);
        } else if let Some(binary) = NativeEnvValue::from((native, "TAILWINDCSS"))
            .0
            .filter(|value| !value.is_empty())
        {
            set_env("TAILWINDCSS_BIN", binary);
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
        if let Some(cache) = &cache {
            CreateDirAll::try_from(cache.clone())?;
        }
        {
            let mut env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
            env.values.remove(OsStr::new("CEF_PATH"));
            if let Some(cache) = cache {
                env.values
                    .insert("CEF_PATH".into(), cache.as_os_str().into());
            }
            if EnvVar::from((&*env, "VMUX_BUILD_PROFILE")).0 == Some(OsStr::new("dev"))
                && !EnvPresent::from((&*env, "CARGO_INCREMENTAL")).0
            {
                env.values.insert("CARGO_INCREMENTAL".into(), "1".into());
            }
        }
        let sccache = || {
            Command::from(CommandSpec(
                &Environment::from(native),
                "sccache",
                &native.checkout.root,
            ))
        };
        let mut probe = sccache();
        probe.arg("--version");
        if !NativeEnvEq::from((native, "VMUX_DISABLE_SCCACHE", "1")).0
            && Output::try_from(Execution::from((probe, false)))
                .is_ok_and(|output| output.status.success())
        {
            let rustc = NativeEnvValue::from((native, "RUSTC"))
                .0
                .unwrap_or_else(|| OsString::from("rustc"));
            let mut probe = sccache();
            probe.arg(&rustc).arg("-vV");
            if Output::try_from(Execution::from((probe, false)))
                .is_ok_and(|output| output.status.success())
            {
                let mut env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
                for name in ["CMAKE_C_COMPILER_LAUNCHER", "CMAKE_CXX_COMPILER_LAUNCHER"] {
                    if !EnvPresent::from((&*env, name)).0 {
                        env.values.insert(name.into(), "sccache".into());
                    }
                }
                if EnvVar::from((&*env, "CI")).0 != Some(OsStr::new("true"))
                    && !EnvPresent::from((&*env, "RUSTC_WRAPPER")).0
                    && EnvVar::from((&*env, "CARGO_INCREMENTAL")).0 != Some(OsStr::new("1"))
                {
                    env.values.insert("RUSTC_WRAPPER".into(), "sccache".into());
                }
            }
        }
        Ok(Self)
    }
}
