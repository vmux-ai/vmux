use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::platform::{DxPlatform, Host};

struct SignalsGuard {
    previous: [usize; 3],
    installed: usize,
}

impl Drop for SignalsGuard {
    fn drop(&mut self) {
        Host::restore_signal_handlers(self.previous, self.installed);
    }
}

#[derive(bevy_ecs::prelude::Resource)]
pub struct Signals {
    _guard: SignalsGuard,
}

impl Signals {
    pub fn install() -> Result<Self> {
        let (previous, installed) = Host::install_signal_handlers()?;
        Ok(Self {
            _guard: SignalsGuard {
                previous,
                installed,
            },
        })
    }
}

struct GroupGuard {
    pid: u32,
    slot: Option<usize>,
    armed: bool,
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if self.armed {
            Host::terminate_signal_group(self.pid);
            self.armed = false;
            if let Some(index) = self.slot.take() {
                Host::disarm_signal_slot(index, self.pid);
            }
        }
    }
}

pub struct Group {
    guard: GroupGuard,
}

impl Group {
    pub(crate) fn new(pid: u32, slot: Option<usize>) -> Self {
        Self {
            guard: GroupGuard {
                pid,
                slot,
                armed: true,
            },
        }
    }

    pub fn disarm(&mut self) {
        self.guard.armed = false;
        if let Some(index) = self.guard.slot.take() {
            Host::disarm_signal_slot(index, self.guard.pid);
        }
    }

    pub fn terminate_and_disarm(&mut self) {
        if self.guard.armed {
            Host::terminate_signal_group(self.guard.pid);
            self.disarm();
        }
    }

    pub(crate) fn wait(
        &mut self,
        child: &mut Child,
        kill_stragglers: bool,
        cancel: &vmux_job::CancelToken,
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
            if Host::check_signal().is_err() || cancel.is_canceled() {
                self.terminate_and_disarm();
                return child.wait();
            }
            thread::sleep(Duration::from_millis(20));
        }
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
        let mut first_group = Host::track_signal_group(first_pid);
        let mut second_group = Host::track_signal_group(second_pid);

        assert!(Host::is_signal_tracked(first_pid));
        assert!(Host::is_signal_tracked(second_pid));
        assert!(Host::signal_active());

        first_group.disarm();
        drop(first_group);

        assert!(!Host::is_signal_tracked(first_pid));
        assert!(Host::is_signal_tracked(second_pid));
        assert!(Host::signal_alive(first_pid));
        assert!(Host::signal_alive(second_pid));

        let _ = first.kill();
        let _ = first.wait();
        second_group.terminate_and_disarm();
        let _ = second.wait();
        assert!(!Host::is_signal_tracked(second_pid));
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
        let mut group = Host::track_signal_group(pid);
        let status = group
            .wait(&mut child, true, &vmux_job::CancelToken::none())
            .unwrap();
        assert!(status.success());
        assert!(!group.guard.armed);
        assert!(group.guard.slot.is_none());
        assert!(!Host::is_signal_tracked(pid));
    }
}
