#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(unix)]
use std::time::{Duration, Instant};

use vmux_extension::ChromeExtensionId;

use super::CHROMIUM_MAJOR;
use super::fixture;

pub(super) fn build_browser_command(
    target: &str,
    browser: &Path,
    temp_root: &Path,
    extension: &Path,
    stderr_path: &Path,
    extensions_root: &vmux_extension::Root,
) -> Result<(Command, Option<PathBuf>), String> {
    let extension_id = String::from(ChromeExtensionId::from_public_key(
        fixture::FIXTURE_PUBLIC_KEY,
    ));
    let mut command = Command::new(browser);
    let child_home = temp_root.join("home");
    let child_tmp = child_home.join("tmp");
    std::fs::create_dir_all(&child_tmp).map_err(|error| error.to_string())?;
    command
        .env_clear()
        .env("HOME", &child_home)
        .env("TMPDIR", &child_tmp)
        .env("USER", "vmux-conformance")
        .env("LOGNAME", "vmux-conformance");
    for name in [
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
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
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
        link_debug_cef_framework(&child_home)?;
        fixture::install_vmux_fixture(&child_home, extension, &extension_id, extensions_root)?;
        command
            .env("VMUX_EXTENSION_CONFORMANCE", "1")
            .env("VMUX_EXTENSION_CONFORMANCE_ID", &extension_id)
            .env("VMUX_TEST", "1")
            .env("VMUX_PROFILE", fixture::CONFORMANCE_PROFILE);
        vmux_home = Some(child_home);
    }
    let stderr_file = std::fs::File::create(stderr_path).map_err(|error| error.to_string())?;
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
        std::fs::remove_dir_all(&destination).map_err(|error| error.to_string())?;
    }
    std::fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
    secure_directory(&destination)?;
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
    let profile = std::env::var("VMUX_CONFORMANCE_BUILD_PROFILE").unwrap_or_else(|_| "dev".into());
    if profile.is_empty()
        || !profile
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(format!("invalid vmux build profile: {profile:?}"));
    }
    Ok(profile)
}

#[cfg(target_os = "macos")]
fn vmux_data_dir(home: &Path) -> Result<PathBuf, String> {
    Ok(home
        .join("Library/Application Support")
        .join(vmux_data_suffix()?))
}

#[cfg(not(target_os = "macos"))]
fn vmux_data_dir(home: &Path) -> Result<PathBuf, String> {
    Ok(home.join("tmp").join(vmux_data_suffix()?))
}

#[cfg(unix)]
pub(super) fn terminate_vmux_service(home: &Path) -> Result<(), String> {
    let pid_path = vmux_data_dir(home)?.join(format!(
        "services/vmux-{}-{}.pid",
        vmux_build_profile()?,
        fixture::CONFORMANCE_PROFILE,
    ));
    let started = Instant::now();
    let pid = loop {
        match std::fs::read_to_string(&pid_path) {
            Ok(pid) => break pid,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && started.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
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
    signal_process(pid, libc::SIGTERM)?;
    let started = Instant::now();
    while process_exists(pid) && started.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(20));
    }
    if process_exists(pid) {
        signal_process(pid, libc::SIGKILL)?;
        let started = Instant::now();
        while process_exists(pid) && started.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    if process_exists(pid) {
        return Err(format!("vmux service {pid} did not exit after SIGKILL"));
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn terminate_vmux_service(_home: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn signal_process(pid: i32, signal: i32) -> Result<(), String> {
    if unsafe { libc::kill(pid, signal) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error.to_string())
    }
}

#[cfg(unix)]
fn process_exists(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

fn copy_diagnostic_directory(source: &Path, destination: &Path) -> Result<(), String> {
    let entries = match std::fs::read_dir(source) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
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
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        secure_directory(parent)?;
    }
    match std::fs::copy(source, destination) {
        Ok(_) => secure_file(destination),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(unix)]
fn secure_directory(path: &Path) -> Result<(), String> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn secure_directory(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn secure_file(path: &Path) -> Result<(), String> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn secure_file(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "macos")]
fn link_debug_cef_framework(home: &Path) -> Result<(), String> {
    let real_home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let source =
        PathBuf::from(real_home).join(".local/share/Chromium Embedded Framework.framework");
    if !source.is_dir() {
        return Err(format!(
            "CEF framework not found at {}; run make setup-cef",
            source.display()
        ));
    }
    let destination = home.join(".local/share/Chromium Embedded Framework.framework");
    let parent = destination.parent().ok_or("CEF link has no parent")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    std::os::unix::fs::symlink(source, destination).map_err(|error| error.to_string())
}

#[cfg(not(target_os = "macos"))]
fn link_debug_cef_framework(_home: &Path) -> Result<(), String> {
    Ok(())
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
