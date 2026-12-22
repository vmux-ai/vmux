use std::fs::Permissions;
use std::io::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(super) fn secure_directory(path: &Path) -> Result<(), String> {
    std::fs::set_permissions(path, Permissions::from_mode(0o700)).map_err(|error| error.to_string())
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(super) fn secure_file(path: &Path) -> Result<(), String> {
    std::fs::set_permissions(path, Permissions::from_mode(0o600)).map_err(|error| error.to_string())
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(super) fn signal_process(pid: i32, signal: i32) -> Result<(), String> {
    if unsafe { libc::kill(pid, signal) } == 0 {
        return Ok(());
    }
    let error = Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(error.to_string())
    }
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(super) fn process_exists(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}
