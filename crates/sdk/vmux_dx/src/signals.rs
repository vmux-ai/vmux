use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use crate::Result;
pub use crate::driver::signals::SignalDriver;
use crate::platform::{DxPlatform, Host};

#[derive(bevy_ecs::prelude::Resource)]
pub struct Signals {
    previous: [usize; 3],
    installed: usize,
}

impl Signals {
    pub fn install() -> Result<Self> {
        let (previous, installed) = SignalDriver::install_raw()?;
        Ok(Self {
            previous,
            installed,
        })
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        SignalDriver::restore_raw(self.previous, self.installed);
    }
}

pub struct Group {
    pub(crate) pid: u32,
    pub(crate) slot: Option<usize>,
    pub(crate) armed: bool,
}

impl Group {
    pub fn disarm(&mut self) {
        self.armed = false;
        if let Some(index) = self.slot.take() {
            SignalDriver::disarm_slot(index, self.pid);
        }
    }

    pub fn terminate_and_disarm(&mut self) {
        if self.armed {
            SignalDriver::terminate_group(self.pid);
            self.disarm();
        }
    }

    pub(crate) fn wait(
        &mut self,
        child: &mut Child,
        kill_stragglers: bool,
    ) -> io::Result<ExitStatus> {
        loop {
            if Host::child_exited(child.id())? {
                if kill_stragglers {
                    self.terminate_and_disarm();
                } else {
                    self.disarm();
                }
                return child.wait();
            }
            if SignalDriver::check().is_err()
                || vmux_job::blocking::BlockingCancellation::canceled()
            {
                self.terminate_and_disarm();
                return child.wait();
            }
            thread::sleep(Duration::from_millis(20));
        }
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
        let mut first_group = SignalDriver::track(first_pid);
        let mut second_group = SignalDriver::track(second_pid);

        assert!(SignalDriver::is_tracked(first_pid));
        assert!(SignalDriver::is_tracked(second_pid));
        assert!(SignalDriver::active());

        first_group.disarm();
        drop(first_group);

        assert!(!SignalDriver::is_tracked(first_pid));
        assert!(SignalDriver::is_tracked(second_pid));
        assert!(SignalDriver::alive(first_pid));
        assert!(SignalDriver::alive(second_pid));

        let _ = first.kill();
        let _ = first.wait();
        second_group.terminate_and_disarm();
        let _ = second.wait();
        assert!(!SignalDriver::is_tracked(second_pid));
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
        let mut group = SignalDriver::track(pid);
        let status = group.wait(&mut child, true).unwrap();
        assert!(status.success());
        assert!(!group.armed);
        assert!(group.slot.is_none());
        assert!(!SignalDriver::is_tracked(pid));
    }
}
