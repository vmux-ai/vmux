use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::Result;
use crate::execution::Failure;
use crate::signals::Group;

const MAX_CHILD_GROUPS: usize = 128;
pub(crate) static CHILD_GROUPS: [AtomicI32; MAX_CHILD_GROUPS] =
    [const { AtomicI32::new(0) }; MAX_CHILD_GROUPS];
static INTERRUPTED: AtomicI32 = AtomicI32::new(0);
const KINDS: [i32; 3] = [1, 2, 15];

unsafe extern "C" {
    fn signal(kind: i32, handler: usize) -> usize;
    fn kill(pid: i32, kind: i32) -> i32;
}

pub struct SignalDriver;

impl SignalDriver {
    #[cfg(any(feature = "development", test))]
    pub fn active() -> bool {
        CHILD_GROUPS.iter().any(|s| s.load(Ordering::Acquire) > 0)
    }

    #[cfg(any(feature = "development", test))]
    pub fn alive(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(vmux_job::process::ProcessGroup::alive)
    }

    pub(crate) fn install_raw() -> Result<([usize; 3], usize)> {
        for slot in &CHILD_GROUPS {
            slot.store(0, Ordering::Release);
        }
        INTERRUPTED.store(0, Ordering::Release);
        let mut previous = [0; 3];
        let mut installed = 0;
        for (index, kind) in KINDS.into_iter().enumerate() {
            let prior = unsafe { signal(kind, Self::forward as *const () as usize) };
            if prior == usize::MAX {
                Self::restore_raw(previous, installed);
                return Err(io::Error::last_os_error().into());
            }
            previous[index] = prior;
            installed += 1;
        }
        Ok((previous, installed))
    }

    pub(crate) fn restore_raw(previous: [usize; 3], installed: usize) {
        for (index, kind) in KINDS.into_iter().enumerate().take(installed) {
            unsafe {
                signal(kind, previous[index]);
            }
        }
    }

    extern "C" fn forward(kind: i32) {
        INTERRUPTED.store(kind, Ordering::Release);
        for slot in &CHILD_GROUPS {
            let group = slot.load(Ordering::Acquire);
            if group > 0 {
                unsafe {
                    kill(-group, kind);
                }
            }
        }
    }

    pub(crate) fn terminate_all_children() {
        for slot in &CHILD_GROUPS {
            let group = slot.load(Ordering::Acquire);
            if group > 0 {
                unsafe {
                    kill(-group, 15);
                }
            }
        }
    }

    pub fn track(pid: u32) -> Group {
        let pgid = i32::try_from(pid).unwrap_or(0);
        let mut slot_index = None;
        if pgid > 0 {
            for (index, slot) in CHILD_GROUPS.iter().enumerate() {
                if slot
                    .compare_exchange(0, pgid, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    slot_index = Some(index);
                    break;
                }
            }
        }
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending != 0 && pgid > 0 {
            unsafe {
                kill(-pgid, pending);
            }
        }
        Group {
            pid,
            slot: slot_index,
            armed: true,
        }
    }

    pub fn terminate_group(pid: u32) {
        vmux_job::process::ProcessGroup::kill_pid(pid);
    }

    pub fn pending() -> Option<i32> {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending == 0 { None } else { Some(pending) }
    }

    pub fn request_interrupt() {
        Self::forward(2);
    }

    pub fn check() -> Result<()> {
        Self::pending().map_or(Ok(()), |p| Err(Failure::interrupted(p).into()))
    }
}
