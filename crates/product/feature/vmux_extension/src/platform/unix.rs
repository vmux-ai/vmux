use std::fs::Permissions;
use std::io::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) struct UnixPath<'a>(pub(super) &'a Path);

impl UnixPath<'_> {
    pub(super) fn secure_directory(self) -> Result<(), String> {
        std::fs::set_permissions(self.0, Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())
    }

    pub(super) fn secure_file(self) -> Result<(), String> {
        std::fs::set_permissions(self.0, Permissions::from_mode(0o600))
            .map_err(|error| error.to_string())
    }
}

#[derive(Clone, Copy)]
pub(super) struct UnixProcess(pub(super) i32);

impl UnixProcess {
    pub(super) fn signal(self, signal: i32) -> Result<(), String> {
        if unsafe { libc::kill(self.0, signal) } == 0 {
            return Ok(());
        }
        let error = Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(())
        } else {
            Err(error.to_string())
        }
    }

    pub(super) fn exists(self) -> bool {
        unsafe { libc::kill(self.0, 0) == 0 }
    }
}
