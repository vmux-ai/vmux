use super::super::device::{Axe, SimulatorDevice};
use crate::storage::axe::AxeProcess;
use crate::storage::simctl::SimctlProcess;
use bevy_ecs::prelude::*;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

#[derive(Component)]
pub(crate) struct SimulatorClipboard {
    pub(super) sender: mpsc::Sender<SimulatorClipboardInput>,
}

impl SimulatorClipboard {
    pub fn start(axe: &Axe, device: &SimulatorDevice) -> io::Result<Self> {
        let runner = SimulatorClipboardRunner {
            axe: axe.path.clone(),
            udid: device.udid.clone(),
        };
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("vmux-simulator-clipboard".into())
            .spawn(move || runner.run(receiver))?;
        Ok(Self { sender })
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
                tracing::error!("simulator clipboard failed: {error}");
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
        AxeProcess(&self.axe).key_combo(&self.udid, key)
    }

    fn sync(&self, source: &str, destination: &str) -> Result<(), String> {
        SimctlProcess(Path::new("xcrun")).pbsync(source, destination)
    }
}
