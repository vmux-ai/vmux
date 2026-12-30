use super::super::device::{Axe, SimulatorDevice};
use crate::storage::axe::{AxeKeyComboFn, AxeProcess};
use crate::storage::simctl::{SimctlPbsyncFn, SimctlProcess};
use bevy_ecs::prelude::*;
use std::io;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

#[derive(Component)]
pub(crate) struct SimulatorClipboard {
    pub(super) sender: mpsc::Sender<SimulatorClipboardInput>,
}

impl TryFrom<(&Axe, &SimulatorDevice)> for SimulatorClipboard {
    type Error = io::Error;

    fn try_from((axe, device): (&Axe, &SimulatorDevice)) -> Result<Self, Self::Error> {
        let axe = axe.path.clone();
        let udid = device.udid.clone();
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("vmux-simulator-clipboard".into())
            .spawn(move || {
                let key_combo = AxeKeyComboFn::from(AxeProcess(&axe));
                let sync = SimctlPbsyncFn::from(SimctlProcess(Path::new("xcrun")));
                for input in receiver {
                    let result = match input {
                        SimulatorClipboardInput::Copy => {
                            key_combo(&udid, 6).and_then(|()| sync(&udid, "host"))
                        }
                        SimulatorClipboardInput::Cut => {
                            key_combo(&udid, 27).and_then(|()| sync(&udid, "host"))
                        }
                        SimulatorClipboardInput::Paste => {
                            sync("host", &udid).and_then(|()| key_combo(&udid, 25))
                        }
                        SimulatorClipboardInput::SelectAll => key_combo(&udid, 4),
                    };
                    if let Err(error) = result {
                        tracing::error!("simulator clipboard failed: {error}");
                    }
                }
            })?;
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
