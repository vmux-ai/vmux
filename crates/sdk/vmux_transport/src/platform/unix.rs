pub(super) struct UnixHost;

impl UnixHost {
    pub(super) fn current_euid() -> u32 {
        unsafe { libc::geteuid() }
    }
}
