use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum OtpPhase {
    Edit,
    Focus,
}

pub struct OtpInputPlugin;

impl Plugin for OtpInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OtpTypeCharRequest>()
            .add_message::<OtpPasteRequest>()
            .add_message::<OtpBackspaceRequest>()
            .add_message::<OtpClearRequest>()
            .add_message::<OtpFocusSlotRequest>()
            .configure_sets(Update, OtpInputSet::Apply)
            .configure_sets(
                Update,
                (OtpPhase::Edit, OtpPhase::Focus)
                    .chain()
                    .in_set(OtpInputSet::Apply),
            )
            .add_systems(
                Update,
                (type_char, paste, backspace).chain().in_set(OtpPhase::Edit),
            )
            .add_systems(Update, (clear, focus_slot).chain().in_set(OtpPhase::Focus));
    }
}

#[vmux_ecs::system_set]
pub enum OtpInputSet {
    Apply,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct OtpEntry {
    pub id: String,
    pub length: usize,
    pub numeric_only: bool,
    pub digits: Vec<Option<char>>,
    pub active_index: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OtpTypeCharRequest {
    pub id: String,
    pub ch: char,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OtpPasteRequest {
    pub id: String,
    pub text: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OtpBackspaceRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OtpClearRequest {
    pub id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OtpFocusSlotRequest {
    pub id: String,
    pub index: usize,
}

fn type_char(
    mut requests: MessageReader<OtpTypeCharRequest>,
    mut entries: Query<(&mut OtpEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut entries {
            if disabled || entry.id != request.id || entry.length == 0 {
                continue;
            }
            let allowed = if entry.numeric_only {
                request.ch.is_ascii_digit()
            } else {
                request.ch.is_ascii_alphanumeric()
            };
            if !allowed {
                continue;
            }
            let len = entry.length;
            if entry.digits.len() != len {
                entry.digits.resize(len, None);
            }
            let idx = entry.active_index.min(len - 1);
            entry.digits[idx] = Some(request.ch.to_ascii_uppercase());
            entry.active_index = (idx + 1).min(len - 1);
        }
    }
}

fn paste(
    mut requests: MessageReader<OtpPasteRequest>,
    mut entries: Query<(&mut OtpEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut entries {
            if disabled || entry.id != request.id || entry.length == 0 {
                continue;
            }
            let len = entry.length;
            if entry.digits.len() != len {
                entry.digits.resize(len, None);
            }
            let filtered: Vec<char> = request
                .text
                .chars()
                .filter(|ch| {
                    if entry.numeric_only {
                        ch.is_ascii_digit()
                    } else {
                        ch.is_ascii_alphanumeric()
                    }
                })
                .map(|ch| ch.to_ascii_uppercase())
                .take(len)
                .collect();
            if filtered.is_empty() {
                continue;
            }
            entry.digits.fill(None);
            for (slot, ch) in filtered.iter().enumerate() {
                entry.digits[slot] = Some(*ch);
            }
            entry.active_index = filtered.len().min(len - 1);
        }
    }
}

fn backspace(
    mut requests: MessageReader<OtpBackspaceRequest>,
    mut entries: Query<(&mut OtpEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut entries {
            if disabled || entry.id != request.id || entry.length == 0 {
                continue;
            }
            let len = entry.length;
            if entry.digits.len() != len {
                entry.digits.resize(len, None);
            }
            let idx = entry.active_index.min(len - 1);
            if entry.digits[idx].is_some() {
                entry.digits[idx] = None;
            } else if idx > 0 {
                entry.active_index = idx - 1;
                entry.digits[idx - 1] = None;
            }
        }
    }
}

fn clear(
    mut requests: MessageReader<OtpClearRequest>,
    mut entries: Query<(&mut OtpEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut entries {
            if !disabled && entry.id == request.id {
                let len = entry.length;
                entry.digits = vec![None; len];
                entry.active_index = 0;
            }
        }
    }
}

fn focus_slot(
    mut requests: MessageReader<OtpFocusSlotRequest>,
    mut entries: Query<(&mut OtpEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut entries {
            if !disabled && entry.id == request.id && entry.length > 0 {
                entry.active_index = request.index.min(entry.length - 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otp_handles_typing_paste_filtering_and_backspace() {
        let mut app = App::new();
        app.add_plugins(OtpInputPlugin);

        let entity = app
            .world_mut()
            .spawn(OtpEntry {
                id: "pair".into(),
                length: 6,
                numeric_only: true,
                digits: vec![None; 6],
                active_index: 0,
            })
            .id();

        app.world_mut().write_message(OtpPasteRequest {
            id: "pair".into(),
            text: "12a-3456".into(),
        });
        app.update();
        let entry = app.world().get::<OtpEntry>(entity).unwrap();
        assert_eq!(
            entry.digits,
            vec![
                Some('1'),
                Some('2'),
                Some('3'),
                Some('4'),
                Some('5'),
                Some('6')
            ]
        );

        app.world_mut()
            .write_message(OtpBackspaceRequest { id: "pair".into() });
        app.world_mut()
            .write_message(OtpBackspaceRequest { id: "pair".into() });
        app.update();
        let entry = app.world().get::<OtpEntry>(entity).unwrap();
        assert_eq!(entry.digits[5], None);
        assert_eq!(entry.digits[4], None);
        assert_eq!(entry.active_index, 4);
    }
}
