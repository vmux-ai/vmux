use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RegisterKind {
    #[default]
    Charwise,
    Linewise,
    Blockwise,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RegisterValue {
    pub text: String,
    pub kind: RegisterKind,
}

impl RegisterValue {
    pub fn charwise(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: RegisterKind::Charwise,
        }
    }

    pub fn linewise(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: RegisterKind::Linewise,
        }
    }
}

#[derive(bevy_ecs::prelude::Component, Default)]
pub struct Registers {
    slots: BTreeMap<char, RegisterValue>,
    pub clipboard_shadow: String,
}

impl Registers {
    pub const UNNAMED: char = '"';
    pub const BLACKHOLE: char = '_';
    pub const SMALL_DELETE: char = '-';
}

pub struct RegistersOps<'a>(pub &'a Registers);

impl<'a> RegistersOps<'a> {
    fn is_clipboard(name: char) -> bool {
        name == '+' || name == '*'
    }

    pub fn read(&self, name: Option<char>) -> Option<&'a RegisterValue> {
        let name = name.unwrap_or(Registers::UNNAMED);
        if name == Registers::BLACKHOLE {
            return None;
        }
        let name = if Self::is_clipboard(name) {
            Registers::UNNAMED
        } else {
            name
        };
        self.0.slots.get(&name.to_ascii_lowercase())
    }
}

pub struct RegistersMut<'a>(pub &'a mut Registers);

impl RegistersMut<'_> {
    pub fn set(&mut self, name: char, value: RegisterValue) {
        self.0.slots.insert(name, value);
    }

    pub fn set_unnamed(&mut self, value: RegisterValue) {
        self.0.slots.insert(Registers::UNNAMED, value);
    }

    pub fn write_yank(&mut self, name: Option<char>, value: RegisterValue) {
        if name == Some(Registers::BLACKHOLE) {
            return;
        }
        match name {
            Some(name) if !RegistersOps::is_clipboard(name) => {
                self.write_named(name, value.clone());
            }
            _ => {
                self.0.slots.insert('0', value.clone());
            }
        }
        self.0.slots.insert(Registers::UNNAMED, value);
    }

    pub fn write_delete(&mut self, name: Option<char>, value: RegisterValue) {
        if name == Some(Registers::BLACKHOLE) {
            return;
        }
        match name {
            Some(name) if !RegistersOps::is_clipboard(name) => {
                self.write_named(name, value.clone());
            }
            _ => {
                let ring = value.kind == RegisterKind::Linewise || value.text.contains('\n');
                if ring {
                    self.shift_numbered();
                    self.0.slots.insert('1', value.clone());
                } else {
                    self.0.slots.insert(Registers::SMALL_DELETE, value.clone());
                }
            }
        }
        self.0.slots.insert(Registers::UNNAMED, value);
    }

    fn write_named(&mut self, name: char, value: RegisterValue) {
        let lower = name.to_ascii_lowercase();
        if name.is_ascii_uppercase()
            && let Some(existing) = self.0.slots.get(&lower)
        {
            let mut merged = existing.clone();
            if merged.kind == RegisterKind::Linewise && !merged.text.ends_with('\n') {
                merged.text.push('\n');
            }
            merged.text.push_str(&value.text);
            if value.kind == RegisterKind::Linewise {
                merged.kind = RegisterKind::Linewise;
            }
            self.0.slots.insert(lower, merged);
            return;
        }
        self.0.slots.insert(lower, value);
    }

    fn shift_numbered(&mut self) {
        for slot in ('1'..='8').rev() {
            let next = char::from(slot as u8 + 1);
            if let Some(value) = self.0.slots.get(&slot).cloned() {
                self.0.slots.insert(next, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yank_populates_unnamed_and_zero() {
        let mut r = Registers::default();
        RegistersMut(&mut r).write_yank(None, RegisterValue::charwise("hi"));
        assert_eq!(RegistersOps(&r).read(None).unwrap().text, "hi");
        assert_eq!(RegistersOps(&r).read(Some('0')).unwrap().text, "hi");
    }

    #[test]
    fn linewise_delete_shifts_the_numbered_ring() {
        let mut r = Registers::default();
        RegistersMut(&mut r).write_delete(None, RegisterValue::linewise("first\n"));
        RegistersMut(&mut r).write_delete(None, RegisterValue::linewise("second\n"));
        assert_eq!(RegistersOps(&r).read(Some('1')).unwrap().text, "second\n");
        assert_eq!(RegistersOps(&r).read(Some('2')).unwrap().text, "first\n");
        assert_eq!(RegistersOps(&r).read(None).unwrap().text, "second\n");
    }

    #[test]
    fn small_delete_avoids_the_numbered_ring() {
        let mut r = Registers::default();
        RegistersMut(&mut r).write_delete(None, RegisterValue::charwise("ab"));
        assert_eq!(
            RegistersOps(&r)
                .read(Some(Registers::SMALL_DELETE))
                .unwrap()
                .text,
            "ab"
        );
        assert!(RegistersOps(&r).read(Some('1')).is_none());
    }

    #[test]
    fn blackhole_discards_without_touching_unnamed() {
        let mut r = Registers::default();
        RegistersMut(&mut r).write_yank(None, RegisterValue::charwise("keep"));
        RegistersMut(&mut r)
            .write_delete(Some(Registers::BLACKHOLE), RegisterValue::charwise("gone"));
        assert_eq!(RegistersOps(&r).read(None).unwrap().text, "keep");
    }

    #[test]
    fn uppercase_register_appends() {
        let mut r = Registers::default();
        RegistersMut(&mut r).write_yank(Some('a'), RegisterValue::charwise("one"));
        RegistersMut(&mut r).write_yank(Some('A'), RegisterValue::charwise("two"));
        assert_eq!(RegistersOps(&r).read(Some('a')).unwrap().text, "onetwo");
    }

    #[test]
    fn yank_to_a_named_register_keeps_zero_untouched() {
        let mut r = Registers::default();
        RegistersMut(&mut r).write_yank(None, RegisterValue::charwise("zero"));
        RegistersMut(&mut r).write_yank(Some('b'), RegisterValue::charwise("named"));
        assert_eq!(RegistersOps(&r).read(Some('0')).unwrap().text, "zero");
        assert_eq!(RegistersOps(&r).read(Some('b')).unwrap().text, "named");
        assert_eq!(RegistersOps(&r).read(None).unwrap().text, "named");
    }
}
