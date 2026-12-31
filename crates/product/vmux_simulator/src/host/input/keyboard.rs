use super::super::device::{Axe, SimulatorDevice};
use crate::event::{HardwareButton, SimulatorKeyModifiers};
use crate::storage::axe::{AxeProcess, AxeRunBatchFn};
use bevy_ecs::prelude::*;
use std::io;
use std::sync::mpsc;
use std::thread;

#[derive(Clone)]
pub(super) struct AxeKeyboardStep {
    text: Option<String>,
    command: Option<String>,
}

impl From<String> for AxeKeyboardStep {
    fn from(value: String) -> Self {
        Self {
            text: Some(value),
            command: None,
        }
    }
}

impl From<u16> for AxeKeyboardStep {
    fn from(code: u16) -> Self {
        Self {
            text: None,
            command: Some(format!("key {code}")),
        }
    }
}

impl From<(u16, SimulatorKeyModifiers)> for AxeKeyboardStep {
    fn from((code, modifiers): (u16, SimulatorKeyModifiers)) -> Self {
        let modifiers = Vec::<u8>::from(modifiers)
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");
        Self {
            text: None,
            command: Some(format!("key-combo --modifiers {modifiers} --key {code}")),
        }
    }
}

impl From<HardwareButton> for AxeKeyboardStep {
    fn from(button: HardwareButton) -> Self {
        Self {
            text: None,
            command: Some(format!("button {}", <&str>::from(button))),
        }
    }
}

#[derive(Component)]
pub(crate) struct SimulatorKeyboard {
    pub(super) sender: mpsc::Sender<AxeKeyboardStep>,
}

impl TryFrom<(&Axe, &SimulatorDevice)> for SimulatorKeyboard {
    type Error = io::Error;

    fn try_from((axe, device): (&Axe, &SimulatorDevice)) -> Result<Self, Self::Error> {
        const MAX_BATCH_KEYS: usize = 256;
        let axe = axe.path.clone();
        let udid = device.udid.clone();
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("vmux-simulator-keyboard".into())
            .spawn(move || {
                let run_batch = AxeRunBatchFn::from(AxeProcess(&axe));
                while let Ok(first) = receiver.recv() {
                    let mut inputs = vec![first];
                    while inputs.len() < MAX_BATCH_KEYS {
                        let Ok(input) = receiver.try_recv() else {
                            break;
                        };
                        inputs.push(input);
                    }
                    let steps = Vec::<String>::from(SimulatorKeyboardBatch { inputs });
                    if let Err(error) = run_batch(&udid, &steps) {
                        tracing::error!("simulator keyboard failed: {error}");
                    }
                }
            })?;
        Ok(Self { sender })
    }
}

struct SimulatorKeyboardBatch {
    inputs: Vec<AxeKeyboardStep>,
}

impl From<SimulatorKeyboardBatch> for Vec<String> {
    fn from(batch: SimulatorKeyboardBatch) -> Self {
        let quote = |text: &str| {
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
        };
        let push_text = |steps: &mut Vec<String>, text: &mut String| {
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
                        steps.push(format!("type {}", quote(&segment)));
                        segment.clear();
                    }
                    steps.push("key 40".to_string());
                    continue;
                }
                segment.push(character);
            }
            if !segment.is_empty() {
                steps.push(format!("type {}", quote(&segment)));
            }
            text.clear();
        };
        let mut steps = Vec::new();
        let mut text = String::new();
        for input in batch.inputs {
            if let Some(value) = input.text {
                text.push_str(&value);
                continue;
            }
            if let Some(command) = input.command {
                push_text(&mut steps, &mut text);
                steps.push(command);
            }
        }
        push_text(&mut steps, &mut text);
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_batch_preserves_order_and_quotes_text() {
        let batch = SimulatorKeyboardBatch {
            inputs: vec![
                AxeKeyboardStep::from("a".to_string()),
                AxeKeyboardStep::from("\"".to_string()),
                AxeKeyboardStep::from(42u16),
                AxeKeyboardStep::from("\\".to_string()),
            ],
        };

        assert_eq!(
            Vec::<String>::from(batch),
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
            inputs: vec![AxeKeyboardStep::from("line1\nline2\r\nli\0ne3".to_string())],
        };
        assert_eq!(
            Vec::<String>::from(batch),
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
