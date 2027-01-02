use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use vmux_extension::ChromeExtensionId;
use vmux_extension::platform::{
    DebugCefFrameworkLinked, ProcessExists, ProcessKilled, ProcessTerminated,
    SUPPORTS_PROCESS_SIGNALS, VmuxDataDir,
};
use vmux_path::{FileModeSet, PrivateDirEnsured, SecurePath};

use super::CHROMIUM_MAJOR;
use super::fixture;

const FORWARDED_ENV_VARS: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "XAUTHORITY",
    "LD_LIBRARY_PATH",
    "DYLD_LIBRARY_PATH",
];

#[derive(Default)]
struct ConformanceProcessEnv {
    forwarded: Vec<(OsString, OsString)>,
    build_profile: Option<String>,
}

struct ProcessConformanceEnv;

impl From<ProcessConformanceEnv> for ConformanceProcessEnv {
    fn from(_: ProcessConformanceEnv) -> Self {
        let mut env = Self::default();
        for (key, value) in env::vars_os() {
            if key == "VMUX_CONFORMANCE_BUILD_PROFILE" {
                if let Ok(raw) = value.into_string() {
                    env.build_profile = Some(raw);
                }
            } else if FORWARDED_ENV_VARS.iter().any(|name| key == *name) {
                env.forwarded.push((key, value));
            }
        }
        env
    }
}

pub(super) fn build_browser_command(
    target: &str,
    browser: &Path,
    temp_root: &Path,
    extension: &Path,
    stderr_path: &Path,
    extensions_root: &vmux_extension::Root,
) -> Result<(Command, Option<PathBuf>), String> {
    let extension_id = String::from(ChromeExtensionId::from(fixture::FIXTURE_PUBLIC_KEY));
    let mut command = Command::new(browser);
    let child_home = temp_root.join("home");
    let child_tmp = child_home.join("tmp");
    fs::create_dir_all(&child_tmp).map_err(|error| error.to_string())?;
    command
        .env_clear()
        .env("HOME", &child_home)
        .env("TMPDIR", &child_tmp)
        .env("USER", "vmux-conformance")
        .env("LOGNAME", "vmux-conformance");
    for (name, value) in ConformanceProcessEnv::from(ProcessConformanceEnv).forwarded {
        command.env(name, value);
    }
    let mut vmux_home = None;
    if target == "chrome" {
        let profile = temp_root.join("chrome-profile");
        command.args([
            format!("--user-data-dir={}", profile.display()),
            format!("--load-extension={}", extension.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--use-mock-keychain".into(),
            format!("chrome-extension://{extension_id}/echo.html"),
        ]);
    } else {
        let _ = DebugCefFrameworkLinked::try_from(child_home.as_path())?;
        fixture::install_vmux_fixture(&child_home, extension, &extension_id, extensions_root)?;
        command
            .env("VMUX_EXTENSION_CONFORMANCE", "1")
            .env("VMUX_EXTENSION_CONFORMANCE_ID", &extension_id)
            .env("VMUX_TEST", "1")
            .env("VMUX_PROFILE", fixture::CONFORMANCE_PROFILE);
        vmux_home = Some(child_home);
    }
    let stderr_file = File::create(stderr_path).map_err(|error| error.to_string())?;
    command
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file));
    Ok((command, vmux_home))
}

pub(super) fn persist_diagnostics(
    target: &str,
    root: &Path,
    stderr_path: &Path,
    vmux_home: Option<&Path>,
) -> Result<(), String> {
    let destination = root.join("diagnostics").join(target);
    if destination.exists() {
        fs::remove_dir_all(&destination).map_err(|error| error.to_string())?;
    }
    PrivateDirEnsured::try_from(destination.as_ref())
        .map(|_| ())
        .map_err(|error| error.to_string())?;
    copy_diagnostic_file(stderr_path, &destination.join("stderr.log"))?;
    if let Some(home) = vmux_home {
        let data = vmux_data_dir(home)?;
        let copied_data = destination.join(vmux_data_suffix()?);
        copy_diagnostic_directory(&data.join("logs"), &copied_data.join("logs"))?;
        copy_diagnostic_file(
            &data
                .join("profiles")
                .join(fixture::CONFORMANCE_PROFILE)
                .join("chrome_debug.log"),
            &copied_data
                .join("profiles")
                .join(fixture::CONFORMANCE_PROFILE)
                .join("chrome_debug.log"),
        )?;
    }
    Ok(())
}

fn vmux_data_suffix() -> Result<PathBuf, String> {
    Ok(match vmux_build_profile()?.as_str() {
        "release" | "local" => PathBuf::from("Vmux"),
        profile => PathBuf::from("Vmux").join(profile),
    })
}

fn vmux_build_profile() -> Result<String, String> {
    let profile = ConformanceProcessEnv::from(ProcessConformanceEnv)
        .build_profile
        .unwrap_or_else(|| "dev".into());
    if profile.is_empty()
        || !profile
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(format!("invalid vmux build profile: {profile:?}"));
    }
    Ok(profile)
}

fn vmux_data_dir(home: &Path) -> Result<PathBuf, String> {
    Ok(VmuxDataDir::from((home, vmux_data_suffix()?.as_path())).0)
}

pub(super) fn terminate_vmux_service(home: &Path) -> Result<(), String> {
    if !SUPPORTS_PROCESS_SIGNALS {
        return Ok(());
    }
    let pid_path = vmux_data_dir(home)?.join(format!(
        "services/vmux-{}-{}.pid",
        vmux_build_profile()?,
        fixture::CONFORMANCE_PROFILE,
    ));
    let started = Instant::now();
    let pid = loop {
        match fs::read_to_string(&pid_path) {
            Ok(pid) => break pid,
            Err(error)
                if error.kind() == ErrorKind::NotFound
                    && started.elapsed() < Duration::from_secs(5) =>
            {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        }
    };
    let pid = pid
        .trim()
        .parse::<i32>()
        .map_err(|error| format!("invalid vmux service PID: {error}"))?;
    if pid <= 1 {
        return Err(format!("invalid vmux service PID: {pid}"));
    }
    let _ = ProcessTerminated::try_from(pid)?;
    let started = Instant::now();
    while ProcessExists::from(pid).0 && started.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(20));
    }
    if ProcessExists::from(pid).0 {
        let _ = ProcessKilled::try_from(pid)?;
        let started = Instant::now();
        while ProcessExists::from(pid).0 && started.elapsed() < Duration::from_secs(1) {
            thread::sleep(Duration::from_millis(20));
        }
    }
    if ProcessExists::from(pid).0 {
        return Err(format!("vmux service {pid} did not exit after SIGKILL"));
    }
    Ok(())
}

fn copy_diagnostic_directory(source: &Path, destination: &Path) -> Result<(), String> {
    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        if file_type.is_file() {
            copy_diagnostic_file(&entry.path(), &destination.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn copy_diagnostic_file(source: &Path, destination: &Path) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        PrivateDirEnsured::try_from(parent.as_ref())
            .map(|_| ())
            .map_err(|error| error.to_string())?;
    }
    match fs::copy(source, destination) {
        Ok(_) => FileModeSet::try_from((destination.as_path(), SecurePath::PRIVATE_FILE_MODE))
            .map(|_| ())
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn verify_chromium_major(browser: &Path) -> Result<(), String> {
    let output = Command::new(browser)
        .arg("--version")
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "browser --version failed with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let version = String::from_utf8_lossy(&output.stdout);
    let major = version
        .split(|character: char| !character.is_ascii_digit())
        .find(|part| !part.is_empty())
        .and_then(|part| part.parse::<u32>().ok())
        .ok_or_else(|| format!("could not parse Chromium version from {version:?}"))?;
    if major != CHROMIUM_MAJOR {
        return Err(format!(
            "expected Chromium {}, found {major}: {}",
            CHROMIUM_MAJOR,
            version.trim()
        ));
    }
    Ok(())
}
