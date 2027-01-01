use std::error::Error;
use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use crate::Result;

struct SignalsGuard {
    previous: [usize; 3],
    installed: usize,
}

impl Drop for SignalsGuard {
    fn drop(&mut self) {
        let _ = crate::platform::SignalHandlersRestored::from((self.previous, self.installed));
    }
}

#[derive(bevy_ecs::prelude::Resource)]
pub struct Signals {
    _guard: SignalsGuard,
}

impl TryFrom<()> for Signals {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        let (previous, installed) =
            crate::platform::SignalHandlersInstalled::try_from(()).map(|value| value.0)?;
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
            let _ = crate::platform::SignalGroupTerminated::from(self.pid);
            self.armed = false;
            if let Some(index) = self.slot.take() {
                let _ = crate::platform::SignalSlotDisarmed::from((index, self.pid));
            }
        }
    }
}

pub struct Group {
    guard: GroupGuard,
    pub(crate) child: Option<Child>,
    pub(crate) kill_stragglers: bool,
    pub(crate) cancel: vmux_job::CancelToken,
}

impl From<(u32, Option<usize>)> for Group {
    fn from((pid, slot): (u32, Option<usize>)) -> Self {
        Self {
            guard: GroupGuard {
                pid,
                slot,
                armed: true,
            },
            child: None,
            kill_stragglers: false,
            cancel: vmux_job::CancelToken::default(),
        }
    }
}

impl TryFrom<&mut Group> for ExitStatus {
    type Error = io::Error;

    fn try_from(group: &mut Group) -> io::Result<Self> {
        let Some(child) = group.child.as_mut() else {
            return Err(io::Error::other("Missing child process for signal group"));
        };
        loop {
            let terminate =
                if crate::platform::ChildExited::try_from(child.id()).map(|value| value.0)? {
                    group.kill_stragglers
                } else if crate::platform::SignalChecked::try_from(())
                    .map(|value| value.0)
                    .is_err()
                    || bool::from(&group.cancel)
                {
                    true
                } else {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                };
            if terminate && group.guard.armed {
                let _ = crate::platform::SignalGroupTerminated::from(group.guard.pid);
            }
            group.guard.armed = false;
            if let Some(index) = group.guard.slot.take() {
                let _ = crate::platform::SignalSlotDisarmed::from((index, group.guard.pid));
            }
            return child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, ExitStatus};

    use super::Group;

    fn disarm(group: &mut Group) {
        group.guard.armed = false;
        if let Some(index) = group.guard.slot.take() {
            let _ = crate::platform::SignalSlotDisarmed::from((index, group.guard.pid));
        }
    }

    fn terminate_and_disarm(group: &mut Group) {
        if group.guard.armed {
            let _ = crate::platform::SignalGroupTerminated::from(group.guard.pid);
            disarm(group);
        }
    }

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
        let mut first_group = crate::platform::TrackedSignalGroup::from(first_pid).0;
        let mut second_group = crate::platform::TrackedSignalGroup::from(second_pid).0;

        assert!(crate::platform::SignalTracked::from(first_pid).0);
        assert!(crate::platform::SignalTracked::from(second_pid).0);
        assert!(crate::platform::SignalPending::from(()).1);

        disarm(&mut first_group);
        drop(first_group);

        assert!(!crate::platform::SignalTracked::from(first_pid).0);
        assert!(crate::platform::SignalTracked::from(second_pid).0);
        assert!(crate::platform::SignalAlive::from(first_pid).0);
        assert!(crate::platform::SignalAlive::from(second_pid).0);

        let _ = first.kill();
        let _ = first.wait();
        terminate_and_disarm(&mut second_group);
        let _ = second.wait();
        assert!(!crate::platform::SignalTracked::from(second_pid).0);
    }

    #[test]
    fn group_wait_disarms_before_reaping_completed_child() {
        let _permit = crate::testing::Permit::acquire();
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let mut group = crate::platform::TrackedSignalGroup::from(pid).0;
        group.child = Some(child);
        group.kill_stragglers = true;
        let status = ExitStatus::try_from(&mut group).unwrap();
        assert!(status.success());
        assert!(!group.guard.armed);
        assert!(group.guard.slot.is_none());
        assert!(!crate::platform::SignalTracked::from(pid).0);
    }
}
