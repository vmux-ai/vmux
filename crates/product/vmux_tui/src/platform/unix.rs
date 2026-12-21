use std::ffi::CStr;
use std::fs::OpenOptions;
use std::mem::MaybeUninit;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::ptr;

pub(super) struct UnixPlatform;

impl UnixPlatform {
    pub(super) fn prepare_preview_open(_path: &Path, options: &mut OpenOptions) -> bool {
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        true
    }

    pub(super) fn apply_pipe_open_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    pub(super) fn login_shell() -> Option<String> {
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
}
