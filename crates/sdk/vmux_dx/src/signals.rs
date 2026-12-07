use std::io;
use std::process::{Child, ExitStatus};
use std::sync::atomic::{AtomicI32, Ordering};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::execution::Failure;

const MAX_CHILD_GROUPS: usize = 128;
static CHILD_GROUPS: [AtomicI32; MAX_CHILD_GROUPS] =
    [const { AtomicI32::new(0) }; MAX_CHILD_GROUPS];
static INTERRUPTED: AtomicI32 = AtomicI32::new(0);
const KINDS: [i32; 3] = [1, 2, 15];

unsafe extern "C" {
    fn signal(kind: i32, handler: usize) -> usize;
    fn kill(pid: i32, kind: i32) -> i32;
}

#[derive(bevy_ecs::prelude::Resource)]
pub struct Signals {
    previous: [usize; 3],
    installed: usize,
}

impl Signals {
    #[cfg(any(feature = "development", test))]
    pub fn active() -> bool {
        CHILD_GROUPS
            .iter()
            .any(|slot| slot.load(Ordering::Acquire) > 0)
    }

    #[cfg(any(feature = "development", test))]
    pub fn alive(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(vmux_spawn::ProcessGroup::alive)
    }

    pub fn install() -> Result<Self> {
        for slot in &CHILD_GROUPS {
            slot.store(0, Ordering::Release);
        }
        INTERRUPTED.store(0, Ordering::Release);
        let mut scope = Signals {
            previous: [0; 3],
            installed: 0,
        };
        for (index, kind) in KINDS.into_iter().enumerate() {
            let previous = unsafe { signal(kind, Self::forward as *const () as usize) };
            if previous == usize::MAX {
                return Err(io::Error::last_os_error().into());
            }
            scope.previous[index] = previous;
            scope.installed += 1;
        }
        Ok(scope)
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
        vmux_spawn::ProcessGroup::kill_pid(pid);
    }

    pub fn pending() -> Option<i32> {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending == 0 { None } else { Some(pending) }
    }

    pub fn request_interrupt() {
        Self::forward(2);
    }

    pub fn check() -> Result<()> {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending != 0 {
            return Err(Failure::interrupted(pending).into());
        }
        Ok(())
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for (index, kind) in KINDS.into_iter().enumerate().take(self.installed) {
            unsafe {
                signal(kind, self.previous[index]);
            }
        }
    }
}

pub struct Group {
    pid: u32,
    slot: Option<usize>,
    armed: bool,
}

impl Group {
    pub fn disarm(&mut self) {
        self.armed = false;
        if let Some(index) = self.slot.take()
            && let Ok(pgid) = i32::try_from(self.pid)
        {
            let _ =
                CHILD_GROUPS[index].compare_exchange(pgid, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    pub fn terminate_and_disarm(&mut self) {
        if self.armed {
            Signals::terminate_group(self.pid);
            self.disarm();
        }
    }

    pub(crate) fn wait(
        &mut self,
        child: &mut Child,
        kill_stragglers: bool,
    ) -> io::Result<ExitStatus> {
        loop {
            if Self::child_exited(child.id())? {
                if kill_stragglers {
                    self.terminate_and_disarm();
                } else {
                    self.disarm();
                }
                return child.wait();
            }
            if Signals::check().is_err() || vmux_job::blocking::BlockingCancellation::canceled() {
                self.terminate_and_disarm();
                return child.wait();
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn child_exited(pid: u32) -> io::Result<bool> {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result != 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(false);
            }
            return Err(error);
        }
        Ok(unsafe { info.si_pid() } != 0)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.terminate_and_disarm();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    #[test]
    fn concurrent_groups_do_not_overwrite_each_other_and_disarm_does_not_kill() {
        let _permit = crate::testing::Permit::acquire();
        let mut first = Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let mut second = Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let first_pid = first.id();
        let second_pid = second.id();
        let mut first_group = Signals::track(first_pid);
        let mut second_group = Signals::track(second_pid);

        assert!(
            CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == first_pid as i32)
        );
        assert!(
            CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == second_pid as i32)
        );
        assert!(Signals::active());

        first_group.disarm();
        drop(first_group);

        assert!(
            !CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == first_pid as i32)
        );
        assert!(
            CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == second_pid as i32)
        );
        assert!(Signals::alive(first_pid));
        assert!(Signals::alive(second_pid));

        let _ = first.kill();
        let _ = first.wait();
        second_group.terminate_and_disarm();
        let _ = second.wait();
        assert!(
            !CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == second_pid as i32)
        );
    }

    #[test]
    fn group_wait_disarms_before_reaping_completed_child() {
        let _permit = crate::testing::Permit::acquire();
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut group = Signals::track(pid);
        let status = group.wait(&mut child, true).unwrap();
        assert!(status.success());
        assert!(!group.armed);
        assert!(group.slot.is_none());
        assert!(
            !CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == pid as i32)
        );
    }
}
