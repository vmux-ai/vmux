#[cfg(feature = "runtime")]
use std::ffi::CStr;
use std::fs::OpenOptions;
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

use super::TuiHostOs;

#[cfg(feature = "framework")]
static TERMINATION_SIGNAL: AtomicI32 = AtomicI32::new(0);

#[cfg(feature = "framework")]
extern "C" fn handle_termination_signal(sig: libc::c_int) {
    TERMINATION_SIGNAL.store(sig, Ordering::SeqCst);
}

impl TuiHostOs for super::Host {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "runtime")]
    fn prepare_preview_open(_path: &Path, options: &mut OpenOptions) -> bool {
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        true
    }

    #[cfg(feature = "runtime")]
    fn apply_pipe_open_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    #[cfg(feature = "runtime")]
    fn login_shell() -> Option<String> {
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
                return None;
            }
            let pwd = unsafe { pwd.assume_init() };
            if pwd.pw_shell.is_null() {
                return None;
            }
            let text = unsafe { CStr::from_ptr(pwd.pw_shell) }
                .to_str()
                .ok()?
                .trim();
            return (!text.is_empty()).then(|| text.to_owned());
        }
        None
    }

    #[cfg(feature = "framework")]
    fn tty_device_path() -> Option<String> {
        let mut buf = [0u8; 256];
        let rc = unsafe {
            libc::ttyname_r(
                libc::STDIN_FILENO,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
            )
        };
        if rc != 0 {
            return None;
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let text = str::from_utf8(&buf[..end]).ok()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    #[cfg(feature = "framework")]
    fn install_termination_signals() {
        TERMINATION_SIGNAL.store(0, Ordering::SeqCst);
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handle_termination_signal as *const () as libc::sighandler_t;
        action.sa_flags = 0;
        unsafe {
            let _ = libc::sigemptyset(&mut action.sa_mask);
            let _ = libc::sigaction(libc::SIGHUP, &action, ptr::null_mut());
            let _ = libc::sigaction(libc::SIGTERM, &action, ptr::null_mut());
        }
    }

    #[cfg(feature = "framework")]
    fn take_termination_signal() -> Option<i32> {
        let sig = TERMINATION_SIGNAL.swap(0, Ordering::SeqCst);
        (sig != 0).then_some(sig)
    }
}
