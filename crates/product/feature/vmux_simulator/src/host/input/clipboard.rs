use super::super::device::{Axe, SimulatorDevice};
use bevy::prelude::*;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;

#[derive(Component)]
pub(crate) struct SimulatorClipboard {
    sender: mpsc::Sender<SimulatorClipboardInput>,
}

impl SimulatorClipboard {
    pub fn start(axe: &Axe, device: &SimulatorDevice) -> io::Result<Self> {
        let runner = SimulatorClipboardRunner {
            axe: axe.path().to_path_buf(),
            udid: device.udid.clone(),
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("vmux-simulator-clipboard".into())
            .spawn(move || runner.run(receiver))?;
        Ok(Self { sender })
    }

    pub(super) fn dispatch(&self, input: SimulatorClipboardInput) {
        if self.sender.send(input).is_err() {
            error!("simulator clipboard worker stopped");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SimulatorClipboardInput {
    Copy,
    Cut,
    Paste,
    SelectAll,
}

struct SimulatorClipboardRunner {
    axe: PathBuf,
    udid: String,
}

impl SimulatorClipboardRunner {
    fn run(&self, receiver: mpsc::Receiver<SimulatorClipboardInput>) {
        for input in receiver {
            if let Err(error) = self.execute(input) {
                error!("simulator clipboard failed: {error}");
            }
        }
    }

    fn execute(&self, input: SimulatorClipboardInput) -> Result<(), String> {
        match input {
            SimulatorClipboardInput::Copy => {
                self.key_combo(6)?;
                self.sync(&self.udid, "host")
            }
            SimulatorClipboardInput::Cut => {
                self.key_combo(27)?;
                self.sync(&self.udid, "host")
            }
            SimulatorClipboardInput::Paste => {
                self.sync("host", &self.udid)?;
                self.key_combo(25)
            }
            SimulatorClipboardInput::SelectAll => self.key_combo(4),
        }
    }

    fn key_combo(&self, key: u8) -> Result<(), String> {
        let output = Command::new(&self.axe)
            .args([
                "key-combo",
                "--modifiers",
                "227",
                "--key",
                &key.to_string(),
                "--udid",
                &self.udid,
            ])
            .env("AXE_HID_STABILIZATION_MS", "200")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not send simulator clipboard shortcut: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(format!(
            "could not send simulator clipboard shortcut: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }

    fn sync(&self, source: &str, destination: &str) -> Result<(), String> {
        let output = Command::new("xcrun")
            .args(["simctl", "pbsync", source, destination])
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not sync simulator clipboard: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(format!(
            "could not sync simulator clipboard: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
