use super::super::device::{Axe, SimulatorDevice};
use crate::event::{HardwareButton, SimulatorKeyModifiers};
use bevy_ecs::prelude::*;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;

#[derive(Clone)]
pub(super) struct AxeKeyboardStep {
    text: Option<String>,
    command: Option<String>,
}

impl AxeKeyboardStep {
    pub(super) fn text(value: String) -> Self {
        Self {
            text: Some(value),
            command: None,
        }
    }

    pub(super) fn key(code: u16) -> Self {
        Self {
            text: None,
            command: Some(format!("key {code}")),
        }
    }

    pub(super) fn modified_key(code: u16, modifiers: SimulatorKeyModifiers) -> Self {
        let modifiers = modifiers
            .hid_codes()
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");
        Self {
            text: None,
            command: Some(format!("key-combo --modifiers {modifiers} --key {code}")),
        }
    }

    pub(super) fn hardware_button(button: HardwareButton) -> Self {
        Self {
            text: None,
            command: Some(format!("button {}", button.as_arg())),
        }
    }
}

#[derive(Component)]
pub(crate) struct SimulatorKeyboard {
    pub(super) sender: mpsc::Sender<AxeKeyboardStep>,
}

impl SimulatorKeyboard {
    pub fn start(axe: &Axe, device: &SimulatorDevice) -> io::Result<Self> {
        let runner = SimulatorKeyboardRunner {
            axe: axe.path.clone(),
            udid: device.udid.clone(),
        };
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("vmux-simulator-keyboard".into())
            .spawn(move || runner.run(receiver))?;
        Ok(Self { sender })
    }
}

struct SimulatorKeyboardRunner {
    axe: PathBuf,
    udid: String,
}

impl SimulatorKeyboardRunner {
    const MAX_BATCH_KEYS: usize = 256;

    fn run(&self, receiver: mpsc::Receiver<AxeKeyboardStep>) {
        while let Ok(first) = receiver.recv() {
            let batch = SimulatorKeyboardBatch::from_receiver(first, &receiver);
            if let Err(error) = self.execute(batch) {
                tracing::error!("simulator keyboard failed: {error}");
            }
        }
    }

    fn execute(&self, batch: SimulatorKeyboardBatch) -> Result<(), String> {
        let mut command = Command::new(&self.axe);
        command
            .arg("batch")
            .args(["--udid", &self.udid])
            .env("AXE_HID_STABILIZATION_MS", "200")
            .stdin(Stdio::null());
        for step in batch.steps() {
            command.arg("--step").arg(step);
        }
        let output = command
            .output()
            .map_err(|error| format!("could not start AXe: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            return Err(format!("AXe exited with {}", output.status));
        }
        Err(stderr)
    }
}

struct SimulatorKeyboardBatch {
    inputs: Vec<AxeKeyboardStep>,
}

impl SimulatorKeyboardBatch {
    fn from_receiver(first: AxeKeyboardStep, receiver: &mpsc::Receiver<AxeKeyboardStep>) -> Self {
        let mut inputs = vec![first];
        while inputs.len() < SimulatorKeyboardRunner::MAX_BATCH_KEYS {
            let Ok(input) = receiver.try_recv() else {
                break;
            };
            inputs.push(input);
        }
        Self { inputs }
    }

    fn steps(self) -> Vec<String> {
        let mut steps = Vec::new();
        let mut text = String::new();
        for input in self.inputs {
            if let Some(value) = input.text {
                text.push_str(&value);
                continue;
            }
            if let Some(command) = input.command {
                Self::push_text(&mut steps, &mut text);
                steps.push(command);
            }
        }
        Self::push_text(&mut steps, &mut text);
        steps
    }

    fn push_text(steps: &mut Vec<String>, text: &mut String) {
        if text.is_empty() {
            return;
        }
        let mut segment = String::new();
        let mut chars = text.chars().peekable();
        while let Some(character) = chars.next() {
            if character == '\0' {
                continue;
            }
            if character == '\r' || character == '\n' {
                if character == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if !segment.is_empty() {
                    steps.push(format!("type {}", Self::quote(&segment)));
                    segment.clear();
                }
                steps.push("key 40".to_string());
                continue;
            }
            segment.push(character);
        }
        if !segment.is_empty() {
            steps.push(format!("type {}", Self::quote(&segment)));
        }
        text.clear();
    }

    fn quote(text: &str) -> String {
        let mut quoted = String::with_capacity(text.len() + 2);
        quoted.push('"');
        for character in text.chars() {
            if matches!(character, '\\' | '"') {
                quoted.push('\\');
            }
            quoted.push(character);
        }
        quoted.push('"');
        quoted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_batch_preserves_order_and_quotes_text() {
        let batch = SimulatorKeyboardBatch {
            inputs: vec![
                AxeKeyboardStep::text("a".into()),
                AxeKeyboardStep::text("\"".into()),
                AxeKeyboardStep::key(42),
                AxeKeyboardStep::text("\\".into()),
            ],
        };

        assert_eq!(
            batch.steps(),
            vec![
                "type \"a\\\"\"".to_string(),
                "key 42".to_string(),
                "type \"\\\\\"".to_string(),
            ]
        );
    }

    #[test]
    fn keyboard_batch_splits_newlines_to_return_and_strips_nul() {
        let batch = SimulatorKeyboardBatch {
            inputs: vec![AxeKeyboardStep::text("line1\nline2\r\nli\0ne3".into())],
        };
        assert_eq!(
            batch.steps(),
            vec![
                "type \"line1\"".to_string(),
                "key 40".to_string(),
                "type \"line2\"".to_string(),
                "key 40".to_string(),
                "type \"line3\"".to_string(),
            ]
        );
    }
}
