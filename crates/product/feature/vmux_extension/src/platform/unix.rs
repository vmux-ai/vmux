use std::io::Error;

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
