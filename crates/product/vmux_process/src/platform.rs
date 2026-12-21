use std::io::Read;
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::ProcessId;

#[cfg(not(unix))]
pub(crate) use other::Platform;
#[cfg(unix)]
pub(crate) use unix::Platform;

#[cfg(not(unix))]
mod other;
#[cfg(unix)]
mod unix;

pub(crate) type PlatformPtyReaderState = <Platform as ProcessPlatform>::PtyReaderState;

pub(crate) trait ProcessPlatform {
    type PtyReaderState: Send;

    fn kill_process_group(pid: u32);

    fn spawn_pty_reader(
        id: ProcessId,
        master: &(dyn MasterPty + Send),
        reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Self::PtyReaderState, JoinHandle<()>), String>;

    fn is_pty_reader_drained(
        master: Option<&(dyn MasterPty + Send)>,
        state: &Self::PtyReaderState,
    ) -> bool;

    fn drain_pty_reader(
        state: &mut Self::PtyReaderState,
        pty_rx: &mut mpsc::UnboundedReceiver<Vec<u8>>,
        master: &mut Option<Box<dyn MasterPty + Send>>,
        reader_thread: Option<JoinHandle<()>>,
    );

    fn build_pty_command_base(
        command: &str,
        args: &[String],
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<CommandBuilder, String>;

    fn finalize_pty_command_env(cmd: &mut CommandBuilder, cwd: &str);

    fn capture_via_pty(shell: &str, args: &[String]) -> Option<Vec<u8>>;

    fn nu_config_paths(shell: &str) -> Option<(String, String)>;
}
