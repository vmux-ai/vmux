use std::collections::BTreeMap;
use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::json;

use crate::Result;

pub(crate) type McpWire = (Child, ChildStdin, BufReader<ChildStdout>, u64);

pub(crate) struct DemoMcp(pub(crate) McpWire);

impl TryFrom<(&Path, &str, &BTreeMap<String, String>)> for DemoMcp {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (cli_bin, profile, env_map): (&Path, &str, &BTreeMap<String, String>),
    ) -> Result<Self> {
        let mut cmd = Command::new(cli_bin);
        cmd.args(["mcp", "--full-tools", "--profile", profile])
            .envs(env_map)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        let init_result = (|| -> Result<_> {
            let mut stdin = child.stdin.take().ok_or("failed to open vmux mcp stdin")?;
            let mut stdout = BufReader::new(
                child
                    .stdout
                    .take()
                    .ok_or("failed to open vmux mcp stdout")?,
            );
            let init = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "vmux-dx-demo", "version": "1" }
                }
            }))?;
            writeln!(stdin, "{init}")?;
            stdin.flush()?;
            let mut line = String::new();
            let _ = stdout.read_line(&mut line)?;
            Ok((stdin, stdout))
        })();
        match init_result {
            Ok((stdin, stdout)) => Ok(Self((child, stdin, stdout, 2u64))),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }
}

impl DemoMcp {
    pub(crate) fn disconnect(wire: McpWire) {
        let mut session = Self(wire);
        let _ = session.0.0.kill();
        let _ = session.0.0.wait();
    }
}
