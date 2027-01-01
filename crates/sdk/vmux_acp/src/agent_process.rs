use std::io;

use tokio::process::{Child, Command};
use vmux_job::process::{Descriptors, ProcessGroup};

use crate::platform::AgentProcessGroup;

pub(crate) struct AgentProcess {
    pub(crate) child: Child,
    pub(crate) group: ProcessGroup,
}

impl TryFrom<&mut Command> for AgentProcess {
    type Error = io::Error;

    fn try_from(command: &mut Command) -> io::Result<Self> {
        command.kill_on_drop(true);
        let _ = AgentProcessGroup::from(command.as_std_mut());
        Descriptors::try_from(command.as_std_mut())?;
        let child = command.spawn()?;
        let group = ProcessGroup::try_from(
            child
                .id()
                .ok_or_else(|| io::Error::other("missing child PID"))?,
        )?;
        Ok(Self { child, group })
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        let _ = <()>::try_from(&self.group);
    }
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;
    use std::time::Duration;

    use tokio::io::AsyncReadExt;
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn an_exited_agent_does_not_leave_descendants_holding_its_output_open() {
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "sleep 30 & printf 'ready\\n'"])
            .stdout(Stdio::piped());
        let mut process = AgentProcess::try_from(&mut command).unwrap();
        let mut output = process.child.stdout.take().unwrap();
        assert!(process.child.wait().await.unwrap().success());
        assert!(process.child.id().is_none());
        drop(process);
        let mut bytes = Vec::new();
        timeout(Duration::from_secs(2), output.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bytes, b"ready\n");
    }

    #[tokio::test]
    async fn aborting_an_agent_task_closes_output_inherited_by_its_descendants() {
        let (ready, started) = oneshot::channel();
        let task = tokio::spawn(async move {
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "sleep 30 & printf 'ready\\n'; wait"])
                .stdout(Stdio::piped());
            let mut process = AgentProcess::try_from(&mut command).unwrap();
            ready.send(process.child.stdout.take().unwrap()).unwrap();
            let _ = process.child.wait().await;
        });
        let mut output = started.await.unwrap();
        let mut ready = [0; 6];
        timeout(Duration::from_secs(2), output.read_exact(&mut ready))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&ready, b"ready\n");
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        let mut bytes = Vec::new();
        timeout(Duration::from_secs(2), output.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        assert!(bytes.is_empty());
    }
}
