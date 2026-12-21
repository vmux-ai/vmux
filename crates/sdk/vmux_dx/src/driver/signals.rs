use crate::Result;
use crate::execution::Failure;
use crate::platform::{DxPlatform, Host};
use crate::signals::Group;

pub struct SignalDriver;

impl SignalDriver {
    #[cfg(any(feature = "development", test))]
    pub fn active() -> bool {
        Host::signal_active()
    }

    #[cfg(any(feature = "development", test))]
    pub fn alive(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(vmux_job::process::ProcessGroup::alive)
    }

    pub(crate) fn install_raw() -> Result<([usize; 3], usize)> {
        Host::install_signal_handlers()
    }

    pub(crate) fn restore_raw(previous: [usize; 3], installed: usize) {
        Host::restore_signal_handlers(previous, installed);
    }

    pub(crate) fn terminate_all_children() {
        Host::terminate_all_children();
    }

    pub fn track(pid: u32) -> Group {
        Host::track_signal_group(pid)
    }

    pub(crate) fn disarm_slot(index: usize, pid: u32) {
        Host::disarm_signal_slot(index, pid);
    }

    #[cfg(test)]
    pub(crate) fn is_tracked(pid: u32) -> bool {
        Host::is_signal_tracked(pid)
    }

    pub fn terminate_group(pid: u32) {
        vmux_job::process::ProcessGroup::kill_pid(pid);
    }

    pub fn pending() -> Option<i32> {
        Host::signal_pending()
    }

    pub fn request_interrupt() {
        Host::request_signal_interrupt();
    }

    pub fn check() -> Result<()> {
        Self::pending().map_or(Ok(()), |p| Err(Failure::interrupted(p).into()))
    }
}
