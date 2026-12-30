use std::io::Error;

#[derive(Clone, Copy)]
pub(super) struct UnixProcess(pub(super) i32);

impl TryFrom<(i32, i32)> for UnixProcess {
    type Error = String;

    fn try_from((pid, signal): (i32, i32)) -> Result<Self, Self::Error> {
        if unsafe { libc::kill(pid, signal) } == 0 {
            return Ok(Self(pid));
        }
        let error = Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(Self(pid))
        } else {
            Err(error.to_string())
        }
    }
}

impl From<UnixProcess> for bool {
    fn from(process: UnixProcess) -> Self {
        unsafe { libc::kill(process.0, 0) == 0 }
    }
}
