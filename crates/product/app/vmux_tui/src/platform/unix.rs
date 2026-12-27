#[cfg(feature = "runtime")]
use std::ffi::CStr;
use std::fs::OpenOptions;
#[cfg(feature = "framework")]
use std::mem;
#[cfg(feature = "runtime")]
use std::mem::MaybeUninit;
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "runtime")]
use std::path::Path;
#[cfg(feature = "framework")]
use std::ptr;
#[cfg(feature = "framework")]
use std::str;
#[cfg(feature = "framework")]
use std::sync::atomic::{AtomicI32, Ordering};

use super::RegularReadFlags;
#[cfg(feature = "runtime")]
use super::{LoginShell, PipeOpenFlags, PreviewOpenPrepared};
#[cfg(feature = "framework")]
use super::{PendingTerminationSignal, TerminationSignalsInstalled, TtyDevicePath};

#[cfg(feature = "framework")]
static TERMINATION_SIGNAL: AtomicI32 = AtomicI32::new(0);

#[cfg(feature = "framework")]
extern "C" fn handle_termination_signal(sig: libc::c_int) {
    TERMINATION_SIGNAL.store(sig, Ordering::SeqCst);
}

impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "runtime")]
impl From<(&Path, &mut OpenOptions)> for PreviewOpenPrepared {
    fn from((_path, options): (&Path, &mut OpenOptions)) -> Self {
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        Self(true)
    }
}

#[cfg(feature = "runtime")]
impl From<&mut OpenOptions> for PipeOpenFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "runtime")]
impl From<()> for LoginShell {
    fn from((): ()) -> Self {
        let uid = unsafe { libc::getuid() };
        let mut capacity = 1024usize;
        while capacity <= 64 * 1024 {
            let mut pwd = MaybeUninit::<libc::passwd>::zeroed();
            let mut result = ptr::null_mut();
            let mut buf = vec![0u8; capacity];
            let rc = loop {
                let rc = unsafe {
                    libc::getpwuid_r(
                        uid,
                        pwd.as_mut_ptr(),
                        buf.as_mut_ptr().cast(),
                        buf.len(),
                        &mut result,
                    )
                };
                if rc != libc::EINTR {
                    break rc;
                }
            };
            if rc == libc::ERANGE {
                capacity *= 2;
                continue;
            }
            if rc != 0 || result.is_null() {
                return Self(None);
            }
            let pwd = unsafe { pwd.assume_init() };
            if pwd.pw_shell.is_null() {
                return Self(None);
            }
            let Some(text) = unsafe { CStr::from_ptr(pwd.pw_shell) }
                .to_str()
                .ok()
                .map(str::trim)
            else {
                return Self(None);
            };
            return Self((!text.is_empty()).then(|| text.to_owned()));
        }
        Self(None)
    }
}

#[cfg(feature = "framework")]
impl From<()> for TtyDevicePath {
    fn from((): ()) -> Self {
        let mut buf = [0u8; 256];
        let rc = unsafe {
            libc::ttyname_r(
                libc::STDIN_FILENO,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
            )
        };
        if rc != 0 {
            return Self(None);
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let Some(text) = str::from_utf8(&buf[..end]).ok().map(str::trim) else {
            return Self(None);
        };
        Self((!text.is_empty()).then(|| text.to_owned()))
    }
}

#[cfg(feature = "framework")]
impl From<()> for TerminationSignalsInstalled {
    fn from((): ()) -> Self {
        TERMINATION_SIGNAL.store(0, Ordering::SeqCst);
        let mut action: libc::sigaction = unsafe { mem::zeroed() };
        action.sa_sigaction = handle_termination_signal as *const () as libc::sighandler_t;
        action.sa_flags = 0;
        unsafe {
            let _ = libc::sigemptyset(&mut action.sa_mask);
            let _ = libc::sigaction(libc::SIGHUP, &action, ptr::null_mut());
            let _ = libc::sigaction(libc::SIGTERM, &action, ptr::null_mut());
        }
        Self(())
    }
}

#[cfg(feature = "framework")]
impl From<()> for PendingTerminationSignal {
    fn from((): ()) -> Self {
        let sig = TERMINATION_SIGNAL.swap(0, Ordering::SeqCst);
        Self((sig != 0).then_some(sig))
    }
}
